use std::{
    fmt,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

fn pool_connections_count(agent: &ureq::Agent) -> usize {
    let debug = format!("{agent:?}");
    debug
        .split("connections: ")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn read_http_head(stream: &mut TcpStream) -> io::Result<Option<String>> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => {
                return Ok((!buf.is_empty()).then(|| String::from_utf8_lossy(&buf).into_owned()));
            }
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    return Ok(Some(String::from_utf8_lossy(&buf).into_owned()));
                }
            }
            Err(err) => return Err(err),
        }
    }
}

fn read_line(stream: &mut dyn Read) -> io::Result<String> {
    let mut buf = Vec::with_capacity(64);
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
        }
        buf.push(byte[0]);
        if byte[0] == b'\n' {
            return Ok(String::from_utf8_lossy(&buf).into_owned());
        }
    }
}

fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.eq_ignore_ascii_case(name).then_some(v.trim())
    })
}

fn request_line_parts(head: &str) -> (&str, &str) {
    let first = head.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    (method, target)
}

#[derive(Debug)]
struct SentinelTlsStream(Box<dyn ureq::ReadWrite>);

impl Read for SentinelTlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for SentinelTlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Every request in this fixture has a deadline or explicit I/O timeouts.
        // Check before the first write, before response reads can reset either timeout.
        let socket = self.0.socket().unwrap();
        assert!(socket.read_timeout()?.is_some());
        assert!(socket.write_timeout()?.is_some());
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl ureq::ReadWrite for SentinelTlsStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.socket()
    }
}

/// Loopback TLS double that exchanges a 1-line handshake banner (`DUMMY-TLS <sni>\n`)
/// so tests verify that CONNECT completed first and that pooled HTTPS sockets are
/// genuinely TLS-wrapped rather than raw CONNECT sockets.
struct RecordingTlsConnector {
    handshakes: Arc<AtomicUsize>,
    fail_first: Arc<AtomicBool>,
}

impl RecordingTlsConnector {
    fn new() -> (Arc<Self>, Arc<AtomicUsize>) {
        let handshakes = Arc::new(AtomicUsize::new(0));
        let connector = Arc::new(Self {
            handshakes: Arc::clone(&handshakes),
            fail_first: Arc::new(AtomicBool::new(false)),
        });
        (connector, handshakes)
    }

    fn failing_first() -> (Arc<Self>, Arc<AtomicUsize>) {
        let (connector, handshakes) = Self::new();
        connector.fail_first.store(true, Ordering::Relaxed);
        (connector, handshakes)
    }
}

impl fmt::Debug for RecordingTlsConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecordingTlsConnector").finish()
    }
}

impl ureq::TlsConnector for RecordingTlsConnector {
    fn connect(
        &self,
        dns_name: &str,
        mut io: Box<dyn ureq::ReadWrite>,
    ) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        self.handshakes.fetch_add(1, Ordering::Relaxed);
        if self.fail_first.swap(false, Ordering::AcqRel) {
            return Err(
                io::Error::new(io::ErrorKind::ConnectionReset, "simulated tls fail").into(),
            );
        }
        writeln!(io, "DUMMY-TLS {dns_name}")?;
        io.flush()?;
        let ack = read_line(&mut io)?;
        if ack.trim() != format!("DUMMY-TLS-OK {dns_name}") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unexpected dummy TLS ack: {ack:?}"),
            )
            .into());
        }
        Ok(Box::new(SentinelTlsStream(io)))
    }
}

#[derive(Clone, Copy)]
enum ConnectResponseMode {
    Standard200,
    ZeroLength200,
    Reject407ZeroLength,
}

#[derive(Clone, Copy)]
enum OriginBehavior {
    KeepAlive,
    CloseIdleAfterFirst,
    ConnectionCloseHeader,
    TruncatedBodyOnce,
    StallOnce(Duration),
}

struct ProxyFixture {
    addr: SocketAddr,
    accepts: Arc<AtomicUsize>,
    connects: Arc<AtomicUsize>,
    origin_requests: Arc<AtomicUsize>,
    cross_leaks: Arc<Mutex<Vec<String>>>,
    seen_connect_auths: Arc<Mutex<Vec<Option<String>>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl ProxyFixture {
    fn start(
        connect_mode: ConnectResponseMode,
        origin_behavior: OriginBehavior,
        expected_auth: Option<&str>,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();

        let accepts = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let origin_requests = Arc::new(AtomicUsize::new(0));
        let cross_leaks = Arc::new(Mutex::new(Vec::new()));
        let seen_connect_auths = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let fault_fired = Arc::new(AtomicBool::new(false));
        let expected_auth = expected_auth.map(str::to_owned);

        let accepts_c = Arc::clone(&accepts);
        let connects_c = Arc::clone(&connects);
        let origin_requests_c = Arc::clone(&origin_requests);
        let cross_leaks_c = Arc::clone(&cross_leaks);
        let seen_connect_auths_c = Arc::clone(&seen_connect_auths);
        let stop_c = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut workers = Vec::new();
            while !stop_c.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        accepts_c.fetch_add(1, Ordering::Relaxed);
                        let connects = Arc::clone(&connects_c);
                        let origin_requests = Arc::clone(&origin_requests_c);
                        let cross_leaks = Arc::clone(&cross_leaks_c);
                        let seen_connect_auths = Arc::clone(&seen_connect_auths_c);
                        let stop_conn = Arc::clone(&stop_c);
                        let fault_fired = Arc::clone(&fault_fired);
                        let expected_auth = expected_auth.clone();

                        workers.push(thread::spawn(move || {
                            stream.set_nonblocking(false).unwrap();
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));

                            let mut tunnel_authority: Option<String> = None;
                            let mut conn_origin_reqs = 0usize;

                            while !stop_conn.load(Ordering::Acquire) {
                                let head = match read_http_head(&mut stream) {
                                    Ok(Some(head)) => head,
                                    Ok(None) => break,
                                    Err(err)
                                        if err.kind() == io::ErrorKind::TimedOut
                                            || err.kind() == io::ErrorKind::WouldBlock =>
                                    {
                                        continue;
                                    }
                                    Err(_) => break,
                                };

                                let (method, target) = request_line_parts(&head);
                                if method == "CONNECT" && tunnel_authority.is_none() {
                                    connects.fetch_add(1, Ordering::Relaxed);
                                    let auth = header_value(&head, "proxy-authorization")
                                        .map(str::to_owned);
                                    seen_connect_auths.lock().unwrap().push(auth.clone());

                                    if expected_auth.is_some() && auth != expected_auth {
                                        let _ = stream.write_all(
                                            b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                                        );
                                        let _ = stream.flush();
                                        break;
                                    }

                                    let connect_resp = match connect_mode {
                                        ConnectResponseMode::Standard200 => {
                                            "HTTP/1.1 200 Connection Established\r\n\r\n"
                                        }
                                        ConnectResponseMode::ZeroLength200 => {
                                            "HTTP/1.1 200 Connection Established\r\nContent-Length: 0\r\n\r\n"
                                        }
                                        ConnectResponseMode::Reject407ZeroLength => {
                                            "HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n"
                                        }
                                    };
                                    if stream.write_all(connect_resp.as_bytes()).is_err() {
                                        break;
                                    }
                                    let _ = stream.flush();
                                    if matches!(
                                        connect_mode,
                                        ConnectResponseMode::Reject407ZeroLength
                                    ) {
                                        break;
                                    }

                                    // Complete the dummy TLS handshake inside the tunnel.
                                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                                    let Ok(banner) = read_line(&mut stream) else {
                                        break;
                                    };
                                    let Some(sni) = banner.trim().strip_prefix("DUMMY-TLS ") else {
                                        cross_leaks.lock().unwrap().push(format!(
                                            "expected dummy TLS banner on tunnel {target}, got {banner:?}"
                                        ));
                                        break;
                                    };
                                    let (host_part, _) =
                                        target.rsplit_once(':').unwrap_or((target, ""));
                                    if sni != host_part {
                                        cross_leaks.lock().unwrap().push(format!(
                                            "SNI {sni} did not match CONNECT target {target}"
                                        ));
                                        break;
                                    }
                                    if writeln!(stream, "DUMMY-TLS-OK {sni}").is_err() {
                                        break;
                                    }
                                    let _ = stream.flush();
                                    let _ =
                                        stream.set_read_timeout(Some(Duration::from_millis(100)));
                                    tunnel_authority = Some(target.to_string());
                                    continue;
                                }

                                let host_header =
                                    header_value(&head, "host").unwrap_or("").to_string();
                                if let Some(ref authority) = tunnel_authority {
                                    let expected_host = authority
                                        .strip_suffix(":443")
                                        .unwrap_or(authority.as_str());
                                    if host_header != expected_host && host_header != *authority {
                                        cross_leaks.lock().unwrap().push(format!(
                                            "Host {host_header:?} leaked into CONNECT tunnel {authority:?}"
                                        ));
                                    }
                                }

                                origin_requests.fetch_add(1, Ordering::Relaxed);
                                conn_origin_reqs += 1;

                                match origin_behavior {
                                    OriginBehavior::StallOnce(delay)
                                        if !fault_fired.swap(true, Ordering::AcqRel) =>
                                    {
                                        thread::sleep(delay);
                                        break;
                                    }
                                    OriginBehavior::TruncatedBodyOnce
                                        if !fault_fired.swap(true, Ordering::AcqRel) =>
                                    {
                                        let _ = stream.write_all(
                                            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: keep-alive\r\n\r\nshort",
                                        );
                                        let _ = stream.flush();
                                        break;
                                    }
                                    _ => {}
                                }

                                let body = format!("{method}|{host_header}|{target}");
                                let conn_hdr = match origin_behavior {
                                    OriginBehavior::ConnectionCloseHeader => "close",
                                    _ => "keep-alive",
                                };
                                let resp = if method.eq_ignore_ascii_case("HEAD") {
                                    format!(
                                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n",
                                        body.len()
                                    )
                                } else {
                                    format!(
                                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n{body}",
                                        body.len()
                                    )
                                };
                                if stream.write_all(resp.as_bytes()).is_err() {
                                    break;
                                }
                                let _ = stream.flush();

                                match origin_behavior {
                                    OriginBehavior::ConnectionCloseHeader => break,
                                    OriginBehavior::CloseIdleAfterFirst
                                        if conn_origin_reqs == 1
                                            && !fault_fired.swap(true, Ordering::AcqRel) =>
                                    {
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }));
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for worker in workers {
                let _ = worker.join();
            }
        });

        Self {
            addr,
            accepts,
            connects,
            origin_requests,
            cross_leaks,
            seen_connect_auths,
            stop,
            handle: Some(handle),
        }
    }

    fn proxy(&self, creds: Option<&str>) -> ureq::Proxy {
        let spec = match creds {
            Some(creds) => format!("http://{creds}@{}", self.addr),
            None => format!("http://{}", self.addr),
        };
        ureq::Proxy::new(spec).unwrap()
    }
}

impl Drop for ProxyFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn https_connect_proxy_reuses_tunnel_with_auth_and_default_port() {
    // base64("alice:secret-token") == "YWxpY2U6c2VjcmV0LXRva2Vu"
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        Some("basic YWxpY2U6c2VjcmV0LXRva2Vu"),
    );
    let (tls, handshakes) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(Some("alice:secret-token")))
        .tls_connector(tls)
        .max_idle_connections_per_host(4)
        .timeout_read(Duration::from_secs(3))
        .timeout_write(Duration::from_secs(3))
        .build();

    for i in 0..5 {
        let body = agent
            .get(&format!("https://alpha.test/req-{i}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(body, format!("GET|alpha.test|/req-{i}"));
    }
    // Explicit :443 must hit the exact same pooled HTTPS tunnel as implicit default port.
    let body = agent
        .get("https://alpha.test:443/default-port")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(body, "GET|alpha.test|/default-port");

    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 1);
    assert_eq!(handshakes.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.origin_requests.load(Ordering::Relaxed), 6);
    assert_eq!(pool_connections_count(&agent), 1);
    assert!(fixture.cross_leaks.lock().unwrap().is_empty());
    assert_eq!(
        *fixture.seen_connect_auths.lock().unwrap(),
        vec![Some("basic YWxpY2U6c2VjcmV0LXRva2Vu".to_string())]
    );
}

#[test]
fn raw_connect_handshake_stream_is_never_pooled() {
    // Case 1: HEAD + Content-Length: 0 on 200 Connection Established must pool only
    // the TLS-wrapped stream (count == 1), never the temporary raw CONNECT clone.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::ZeroLength200,
        OriginBehavior::KeepAlive,
        None,
    );
    let (tls, handshakes) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .max_idle_connections_per_host(4)
        .timeout(Duration::from_secs(3))
        .build();

    let resp = agent.head("https://head.test/check").call().unwrap();
    assert_eq!(resp.status(), 200);
    drop(resp);
    assert_eq!(pool_connections_count(&agent), 1);

    let body = agent
        .get("https://head.test/after-head")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(body, "GET|head.test|/after-head");
    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 1);
    assert_eq!(handshakes.load(Ordering::Relaxed), 1);
    assert_eq!(pool_connections_count(&agent), 1);
    assert!(fixture.cross_leaks.lock().unwrap().is_empty());
    drop(agent);
    drop(fixture);

    // Case 2: TLS fails after 200 Connection Established with Content-Length: 0.
    // The pool must stay completely empty so the next HTTPS request cannot pull
    // a raw plaintext socket out of the pool.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::ZeroLength200,
        OriginBehavior::KeepAlive,
        None,
    );
    let (tls, handshakes) = RecordingTlsConnector::failing_first();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .max_idle_connections_per_host(4)
        .timeout(Duration::from_secs(3))
        .build();

    assert!(agent.get("https://fail-tls.test/one").call().is_err());
    assert_eq!(pool_connections_count(&agent), 0);

    let body = agent
        .get("https://fail-tls.test/two")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(body, "GET|fail-tls.test|/two");
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 2);
    assert_eq!(handshakes.load(Ordering::Relaxed), 2);
    assert_eq!(pool_connections_count(&agent), 1);
    assert!(fixture.cross_leaks.lock().unwrap().is_empty());
    drop(agent);
    drop(fixture);

    // Case 3: 407 Proxy Authentication Required with Content-Length: 0 must not pool.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Reject407ZeroLength,
        OriginBehavior::KeepAlive,
        None,
    );
    let (tls, handshakes) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .max_idle_connections_per_host(4)
        .timeout(Duration::from_secs(3))
        .build();

    assert!(agent.get("https://rejected.test/").call().is_err());
    assert_eq!(handshakes.load(Ordering::Relaxed), 0);
    assert_eq!(pool_connections_count(&agent), 0);
}

#[test]
fn http_forward_proxy_reuses_connection() {
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        None,
    );
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .max_idle_connections_per_host(4)
        .timeout(Duration::from_secs(3))
        .build();

    for i in 0..5 {
        let body = agent
            .get(&format!("http://alpha.test:8080/item-{i}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(
            body,
            format!("GET|alpha.test:8080|http://alpha.test:8080/item-{i}")
        );
    }

    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.origin_requests.load(Ordering::Relaxed), 5);
    assert_eq!(pool_connections_count(&agent), 1);
}

#[test]
fn proxied_pool_isolates_destinations_ports_schemes_and_proxies() {
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        None,
    );
    let (tls, handshakes) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .max_idle_connections_per_host(4)
        .timeout(Duration::from_secs(3))
        .build();

    for url in [
        "https://alpha.test/1",
        "https://alpha.test/2",
        "https://beta.test/1",
        "https://beta.test/2",
        "https://alpha.test:8443/1",
        "https://alpha.test:8443/2",
        "http://alpha.test:8443/1",
        "http://alpha.test:8443/2",
    ] {
        let body = agent.get(url).call().unwrap().into_string().unwrap();
        assert!(!body.is_empty());
    }

    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 4);
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 3);
    assert_eq!(handshakes.load(Ordering::Relaxed), 3);
    assert_eq!(fixture.origin_requests.load(Ordering::Relaxed), 8);
    assert_eq!(pool_connections_count(&agent), 4);
    assert!(fixture.cross_leaks.lock().unwrap().is_empty());

    // Two distinct proxies (with distinct auth) to the same destination stay isolated
    // and each reuses its own tunnel.
    let proxy_a = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        Some("basic dXNlcjE6cGFzczE="), // user1:pass1
    );
    let proxy_b = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        Some("basic dXNlcjI6cGFzczI="), // user2:pass2
    );
    let (tls_a, hs_a) = RecordingTlsConnector::new();
    let (tls_b, hs_b) = RecordingTlsConnector::new();
    let agent_a = ureq::AgentBuilder::new()
        .proxy(proxy_a.proxy(Some("user1:pass1")))
        .tls_connector(tls_a)
        .timeout(Duration::from_secs(3))
        .build();
    let agent_b = ureq::AgentBuilder::new()
        .proxy(proxy_b.proxy(Some("user2:pass2")))
        .tls_connector(tls_b)
        .timeout(Duration::from_secs(3))
        .build();

    for i in 0..3 {
        let a = agent_a
            .get(&format!("https://shared.test/a-{i}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let b = agent_b
            .get(&format!("https://shared.test/b-{i}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(a, format!("GET|shared.test|/a-{i}"));
        assert_eq!(b, format!("GET|shared.test|/b-{i}"));
    }

    assert_eq!(proxy_a.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(proxy_a.connects.load(Ordering::Relaxed), 1);
    assert_eq!(hs_a.load(Ordering::Relaxed), 1);
    assert_eq!(proxy_b.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(proxy_b.connects.load(Ordering::Relaxed), 1);
    assert_eq!(hs_b.load(Ordering::Relaxed), 1);
    assert!(proxy_a.cross_leaks.lock().unwrap().is_empty());
    assert!(proxy_b.cross_leaks.lock().unwrap().is_empty());
}

#[test]
fn direct_loopback_http_and_https_still_reuse_connections() {
    // Direct HTTP
    let http_fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::KeepAlive,
        None,
    );
    let direct_http = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout(Duration::from_secs(3))
        .build();
    for i in 0..4 {
        let body = direct_http
            .get(&format!("http://{}/direct-{i}", http_fixture.addr))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(body.ends_with(&format!("|/direct-{i}")));
    }
    assert_eq!(http_fixture.accepts.load(Ordering::Relaxed), 1);
    assert_eq!(http_fixture.origin_requests.load(Ordering::Relaxed), 4);
    assert_eq!(pool_connections_count(&direct_http), 1);

    // Direct HTTPS via loopback resolver + dummy TLS connector (no proxy).
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let accepts = Arc::new(AtomicUsize::new(0));
    let reqs = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let accepts_c = Arc::clone(&accepts);
    let reqs_c = Arc::clone(&reqs);
    let stop_c = Arc::clone(&stop);

    let server = thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_c.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    accepts_c.fetch_add(1, Ordering::Relaxed);
                    let reqs = Arc::clone(&reqs_c);
                    let stop_conn = Arc::clone(&stop_c);
                    workers.push(thread::spawn(move || {
                        stream.set_nonblocking(false).unwrap();
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let Ok(banner) = read_line(&mut stream) else {
                            return;
                        };
                        let Some(sni) = banner.trim().strip_prefix("DUMMY-TLS ") else {
                            return;
                        };
                        if writeln!(stream, "DUMMY-TLS-OK {sni}").is_err() {
                            return;
                        }
                        let _ = stream.flush();
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                        while !stop_conn.load(Ordering::Acquire) {
                            match read_http_head(&mut stream) {
                                Ok(Some(head)) => {
                                    reqs.fetch_add(1, Ordering::Relaxed);
                                    let (_, target) = request_line_parts(&head);
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{target}",
                                        target.len()
                                    );
                                    if stream.write_all(resp.as_bytes()).is_err() {
                                        break;
                                    }
                                    let _ = stream.flush();
                                }
                                Ok(None) => break,
                                Err(err)
                                    if err.kind() == io::ErrorKind::TimedOut
                                        || err.kind() == io::ErrorKind::WouldBlock =>
                                {
                                    continue;
                                }
                                Err(_) => break,
                            }
                        }
                    }));
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
        for worker in workers {
            let _ = worker.join();
        }
    });

    let (tls, handshakes) = RecordingTlsConnector::new();
    let direct_https = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .tls_connector(tls)
        .resolver(move |netloc: &str| {
            if netloc == "direct.test:443" {
                Ok(vec![addr])
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    format!("unexpected resolve {netloc}"),
                ))
            }
        })
        .timeout(Duration::from_secs(3))
        .build();

    for i in 0..4 {
        let body = direct_https
            .get(&format!("https://direct.test/tls-{i}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(body, format!("/tls-{i}"));
    }

    assert_eq!(accepts.load(Ordering::Relaxed), 1);
    assert_eq!(handshakes.load(Ordering::Relaxed), 1);
    assert_eq!(reqs.load(Ordering::Relaxed), 4);
    assert_eq!(pool_connections_count(&direct_https), 1);

    drop(direct_https);
    stop.store(true, Ordering::Release);
    server.join().unwrap();
}

#[test]
fn proxied_dropped_close_and_slow_connections_do_not_poison_pool() {
    // 1. Clean idle FIN between proxied HTTPS requests: pool discards dead socket
    //    via server_closed() and opens a fresh tunnel transparently.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::CloseIdleAfterFirst,
        None,
    );
    let (tls, handshakes) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .timeout(Duration::from_secs(3))
        .build();

    let first = agent
        .get("https://idle-fin.test/1")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(first, "GET|idle-fin.test|/1");
    assert_eq!(pool_connections_count(&agent), 1);

    // Give the server thread a brief moment to send FIN on the idle tunnel.
    thread::sleep(Duration::from_millis(30));

    let second = agent
        .get("https://idle-fin.test/2")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(second, "GET|idle-fin.test|/2");
    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 2);
    assert_eq!(fixture.connects.load(Ordering::Relaxed), 2);
    assert_eq!(handshakes.load(Ordering::Relaxed), 2);
    drop(agent);
    drop(fixture);

    // 2. Connection: close through proxy is not returned to pool.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::ConnectionCloseHeader,
        None,
    );
    let (tls, _) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .timeout(Duration::from_secs(3))
        .build();
    let _ = agent
        .get("https://close-hdr.test/1")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(pool_connections_count(&agent), 0);
    let _ = agent
        .get("https://close-hdr.test/2")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(fixture.accepts.load(Ordering::Relaxed), 2);
    assert_eq!(pool_connections_count(&agent), 0);
    drop(agent);
    drop(fixture);

    // 3. Slow/stalled proxied response times out cleanly without poisoning pool.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::StallOnce(Duration::from_millis(600)),
        None,
    );
    let (tls, _) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .timeout(Duration::from_millis(200))
        .build();
    let (done_tx, done_rx) = mpsc::channel();
    let agent_clone = agent.clone();
    let caller = thread::spawn(move || {
        let res = agent_clone.get("https://slow.test/1").call();
        let _ = done_tx.send(res.is_err());
    });
    assert!(done_rx.recv_timeout(Duration::from_secs(3)).unwrap());
    caller.join().unwrap();
    assert_eq!(pool_connections_count(&agent), 0);

    let ok = agent
        .get("https://slow.test/2")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(ok, "GET|slow.test|/2");
    assert_eq!(pool_connections_count(&agent), 1);
    drop(agent);
    drop(fixture);

    // 4. Premature EOF mid-body does not return a broken stream to the pool.
    let fixture = ProxyFixture::start(
        ConnectResponseMode::Standard200,
        OriginBehavior::TruncatedBodyOnce,
        None,
    );
    let (tls, _) = RecordingTlsConnector::new();
    let agent = ureq::AgentBuilder::new()
        .proxy(fixture.proxy(None))
        .tls_connector(tls)
        .timeout(Duration::from_secs(3))
        .build();
    let resp = agent.get("https://trunc.test/1").call().unwrap();
    assert!(resp.into_string().is_err());
    assert_eq!(pool_connections_count(&agent), 0);

    let ok = agent
        .get("https://trunc.test/2")
        .call()
        .unwrap()
        .into_string()
        .unwrap();
    assert_eq!(ok, "GET|trunc.test|/2");
    assert_eq!(pool_connections_count(&agent), 1);
}

#[test]
fn chunked_reads_distinguish_empty_buffers_from_truncated_bodies() {
    for size in [1, 16] {
        let mut reader = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"
            .parse::<ureq::Response>()
            .unwrap()
            .into_reader();
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        let mut received = Vec::new();
        let mut buf = vec![0; size];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => panic!("truncated chunk reported as complete"),
                Ok(n) => received.extend_from_slice(&buf[..n]),
                Err(e) => {
                    assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
                    break;
                }
            }
        }
        assert_eq!(received, b"ab");
    }
}

#[test]
fn response_uses_final_headers_and_preserves_the_reason_phrase() {
    let response = concat!(
        "HTTP/1.1 103 Early Hints\r\nLink: placeholder\r\n\r\n",
        "HTTP/1.1 200 Déplacé\r\nBroken\r\n",
        "Content-Type: text/plain; format=flowed; CHARSET=\"windows-1251\"; x=y\r\n",
        "Content-Length: 2\r\n\r\nOK",
    )
    .parse::<ureq::Response>()
    .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.status_text(), "Déplacé");
    assert_eq!(response.header("Link"), None);
    assert_eq!(response.header("Broken"), None);
    assert_eq!(response.charset(), "windows-1251");
    assert_eq!(response.into_string().unwrap(), "OK");

    for status in ["HTTP/1x1 200", "HTTP/1.1 +12", "HTTP/1.1 000"] {
        let err = format!("{status} OK\r\n\r\n")
            .parse::<ureq::Response>()
            .unwrap_err();
        assert_eq!(err.kind(), ureq::ErrorKind::BadStatus);
    }
}

#[test]
fn ordinary_headers_replace_case_insensitively() {
    let request = ureq::get("https://example.test")
        .set("Content-Type", "application/json")
        .set("content-type", "text/plain");
    assert_eq!(request.all("Content-Type"), ["text/plain"]);
}

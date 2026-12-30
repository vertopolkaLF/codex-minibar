use base64::{prelude::BASE64_STANDARD, Engine};

use crate::{
    error::{Error, ErrorKind},
    Response,
};

/// Proxy protocol
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Proto {
    HTTP,
    SOCKS4,
    SOCKS4A,
    SOCKS5,
}

/// Proxy server definition
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Proxy {
    pub(crate) server: String,
    pub(crate) port: u32,
    pub(crate) user: Option<String>,
    pub(crate) password: Option<String>,
    pub(crate) proto: Proto,
}

impl Proxy {
    fn parse_address(authority: &str) -> Result<(String, Option<u32>), Error> {
        let invalid = || ErrorKind::InvalidProxyUrl.new();
        let (server, port) = if authority.starts_with('[') {
            let end = authority.find(']').ok_or_else(invalid)?;
            authority[1..end]
                .parse::<std::net::Ipv6Addr>()
                .map_err(|_| invalid())?;
            let (server, suffix) = authority.split_at(end + 1);
            let port = if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or_else(invalid)?)
            };
            (server, port)
        } else {
            authority
                .split_once(':')
                .map_or((authority, None), |(s, p)| (s, Some(p)))
        };
        if server.is_empty() {
            return Err(invalid());
        }
        let port = port
            .map(|p| p.parse::<u16>().map(u32::from).map_err(|_| invalid()))
            .transpose()?;
        Ok((server.to_owned(), port))
    }

    pub(crate) fn use_authorization(&self) -> bool {
        self.user.is_some() && self.password.is_some()
    }

    pub(crate) fn try_from_system() -> Option<Self> {
        macro_rules! try_env {
            ($($env:literal),+) => {
                $(
                    if let Ok(env) = std::env::var($env) {
                        if let Ok(proxy) = Self::new(env) {
                            return Some(proxy);
                        }
                    }
                )+
            };
        }

        try_env!(
            "ALL_PROXY",
            "all_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy"
        );
        None
    }

    /// Create a proxy from a format string.
    /// # Arguments:
    /// * `proxy` - a str of format `<protocol>://<user>:<password>@<host>:port` . All parts except host are optional.
    /// # Protocols
    /// * `http`: HTTP
    /// * `socks4`: SOCKS4 (requires socks feature)
    /// * `socks4a`: SOCKS4A (requires socks feature)
    /// * `socks5` and `socks`: SOCKS5 (requires socks feature)
    /// # Examples
    /// * `http://127.0.0.1:8080`
    /// * `socks5://john:smith@socks.google.com`
    /// * `john:smith@socks.google.com:8000`
    /// * `localhost`
    pub fn new<S: AsRef<str>>(proxy: S) -> Result<Self, Error> {
        let proxy = proxy.as_ref().trim_end_matches('/');
        let (scheme, authority) = proxy.split_once("://").unwrap_or(("http", proxy));
        let proto = match scheme {
            "http" => Proto::HTTP,
            "socks4" => Proto::SOCKS4,
            "socks4a" => Proto::SOCKS4A,
            "socks" | "socks5" => Proto::SOCKS5,
            _ => return Err(ErrorKind::InvalidProxyUrl.new()),
        };
        let (user, password, address) =
            if let Some((credentials, address)) = authority.rsplit_once('@') {
                let (user, password) = credentials
                    .split_once(':')
                    .ok_or_else(|| ErrorKind::InvalidProxyUrl.new())?;
                (Some(user.to_owned()), Some(password.to_owned()), address)
            } else {
                (None, None, authority)
            };
        let (server, port) = Self::parse_address(address)?;

        Ok(Self {
            server,
            user,
            password,
            port: port.unwrap_or(match proto {
                Proto::HTTP => 80,
                Proto::SOCKS4 | Proto::SOCKS4A | Proto::SOCKS5 => 1080,
            }),
            proto,
        })
    }

    pub(crate) fn connect<S: AsRef<str>>(&self, host: S, port: u16, user_agent: &str) -> String {
        let authorization = if self.use_authorization() {
            let creds = BASE64_STANDARD.encode(format!(
                "{}:{}",
                self.user.clone().unwrap_or_default(),
                self.password.clone().unwrap_or_default()
            ));

            match self.proto {
                Proto::HTTP => format!("Proxy-Authorization: basic {}\r\n", creds),
                _ => String::new(),
            }
        } else {
            String::new()
        };

        format!(
            "CONNECT {}:{} HTTP/1.1\r\n\
Host: {}:{}\r\n\
User-Agent: {}\r\n\
Proxy-Connection: Keep-Alive\r\n\
{}\
\r\n",
            host.as_ref(),
            port,
            host.as_ref(),
            port,
            user_agent,
            authorization
        )
    }

    pub(crate) fn verify_response(response: &Response) -> Result<(), Error> {
        match response.status() {
            200 => Ok(()),
            401 | 407 => Err(ErrorKind::ProxyUnauthorized.new()),
            _ => Err(ErrorKind::ProxyConnect.new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proxy_fakeproto() {
        assert!(Proxy::new("fakeproto://localhost").is_err());
    }

    #[test]
    fn parse_proxy_user_pass_server_port() {
        for (prefix, suffix, proto) in [
            ("", "", Proto::HTTP),
            ("http://", "", Proto::HTTP),
            ("http://", "/", Proto::HTTP),
            ("socks4://", "", Proto::SOCKS4),
            ("socks4a://", "", Proto::SOCKS4A),
            ("socks://", "", Proto::SOCKS5),
            ("socks5://", "", Proto::SOCKS5),
        ] {
            let proxy =
                Proxy::new(format!("{}user:p@ssw0rd@localhost:9999{}", prefix, suffix)).unwrap();
            assert_eq!(proxy.user.as_deref(), Some("user"));
            assert_eq!(proxy.password.as_deref(), Some("p@ssw0rd"));
            assert_eq!(proxy.server, "localhost");
            assert_eq!(proxy.port, 9999);
            assert_eq!(proxy.proto, proto);
        }
    }

    #[test]
    fn proxy_addresses() {
        let proxy = Proxy::new("http://[::1]:8080").unwrap();
        assert_eq!(proxy.server, "[::1]");
        assert_eq!(proxy.port, 8080);
        for invalid in [
            "localhost:bad",
            "localhost:",
            "localhost:65536",
            ":80",
            "[::1]other",
            "[missing",
        ] {
            assert!(Proxy::new(invalid).is_err());
        }
    }

    #[test]
    fn parse_proxy_server_port() {
        let proxy = Proxy::new("localhost:9999").unwrap();
        assert_eq!(proxy.user, None);
        assert_eq!(proxy.password, None);
        assert_eq!(proxy.server, String::from("localhost"));
        assert_eq!(proxy.port, 9999);
    }

    #[test]
    fn parse_proxy_server() {
        let proxy = Proxy::new("localhost").unwrap();
        assert_eq!(proxy.user, None);
        assert_eq!(proxy.password, None);
        assert_eq!(proxy.server, String::from("localhost"));
    }
}

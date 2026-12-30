use std::error;
use std::io;
use std::thread;
use std::time::Duration;
use std::{env, sync::Arc};

type Error = Box<dyn error::Error>;

fn perform(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    data: &[u8],
    print_headers: bool,
) -> Result<(), Error> {
    let req = agent.request(method, url);
    let response = if method == "GET" && data.is_empty() {
        req.call()?
    } else {
        req.send_bytes(data)?
    };
    if print_headers {
        println!(
            "{} {} {}",
            response.http_version(),
            response.status(),
            response.status_text()
        );
        for h in response.headers_names() {
            println!("{}: {}", h, response.header(&h).unwrap_or_default());
        }
        println!();
    }
    let mut reader = response.into_reader();
    io::copy(&mut reader, &mut io::stdout())?;
    Ok(())
}

fn main() {
    match main2() {
        Ok(()) => {}
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    }
}

fn main2() -> Result<(), Error> {
    let mut args = env::args().skip(1).peekable();
    if args.peek().is_none() {
        println!(
            r##"Usage: {:#?} url [url ...]

-i            Include headers when printing response
-X <method>   Use the given request method (GET, POST, etc)
-d <string>   Use the given data as the request body (useful for POST)
--wait <n>    Wait n seconds between requests
-m <time>     Max time for the entire request
-ct <time>    Connection timeout
--native-tls  Use native-tls

Fetch url and copy it to stdout.
"##,
            env::current_exe()?
        );
        return Ok(());
    }
    env_logger::init();
    let mut builder = ureq::builder()
        .timeout_connect(Duration::from_secs(30))
        .timeout(Duration::from_secs(300));
    let mut nonflags: Vec<String> = vec![];

    let mut print_headers: bool = false;
    let mut method: String = "GET".into();
    let mut data: Vec<u8> = vec![];
    let mut wait = Duration::new(0, 0);
    while let Some(arg) = args.next() {
        match arg.as_ref() {
            "-i" => print_headers = true,
            "-X" => method = args.next().ok_or("flag -X requires a value")?,
            "-d" => data = args.next().ok_or("flag -d requires a value")?.into(),
            "--wait" => {
                wait = Duration::from_secs(args.next().ok_or("missing --wait value")?.parse()?);
            }
            "--native-tls" => {
                builder = builder.tls_connector(Arc::new(native_tls::TlsConnector::new()?));
            }
            "-m" | "-ct" => {
                let seconds = args.next().ok_or("missing timeout")?.parse()?;
                let timeout = Duration::try_from_secs_f64(seconds)?;
                builder = if arg == "-m" {
                    builder.timeout(timeout)
                } else {
                    builder.timeout_connect(timeout)
                };
            }
            arg => {
                if arg.starts_with("-") {
                    return Err(format!("unrecognized flag '{}'", arg).into());
                }
                nonflags.push(arg.to_owned());
            }
        }
    }

    let agent = builder.build();

    for (i, url) in nonflags.iter().enumerate() {
        perform(&agent, &method, url, &data, print_headers)?;
        if i != nonflags.len() - 1 {
            thread::sleep(wait);
        }
    }
    Ok(())
}

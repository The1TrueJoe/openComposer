//! How to reach a controller: directly, or through a SOCKS5 proxy. Every crate that talks to a
//! controller opens its connections here (TCP streams, HTTP clients, and a local forward for
//! libraries that only dial by address), so a site's proxy applies to all of them.
//!
//! What it is not: discovery. Broadcast and neighbour-table lookups only see this computer's own
//! networks and stay where they are.
//!
//! A proxy is written as a URL: `socks5://[user:password@]host:port`. Names are resolved by the
//! proxy (`socks5h` behaviour), so a controller's name or address on its own network works.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use percent_encoding::percent_decode_str;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio_socks::tcp::Socks5Stream;

/// How long one connect may take, through a proxy or not.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// A connected byte stream, direct or proxied.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send + 'static {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Io for T {}

pub type Stream = Box<dyn Io>;

#[derive(Debug, thiserror::Error)]
pub enum RouteError {
    #[error(
        "\"{0}\" isn't a proxy address: write it as socks5://host:port (with user:password@ if it needs a login)"
    )]
    Unparsed(String),
    #[error("\"{0}\" isn't a SOCKS5 proxy: only socks5:// (and socks5h://) proxies are supported")]
    Scheme(String),
}

/// A SOCKS5 proxy and its login, if it wants one.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Socks5 {
    pub host: String,
    pub port: u16,
    pub login: Option<(String, String)>,
}

/// Without the password: routes end up in logs.
impl std::fmt::Debug for Socks5 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Socks5")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.login.as_ref().map(|(u, _)| u))
            .finish()
    }
}

impl Socks5 {
    /// As reqwest takes it, the login in the URL.
    fn url(&self) -> String {
        let mut u = url::Url::parse(&format!("socks5h://{}", host_port(&self.host, self.port)))
            .expect("a host and port make a URL");
        if let Some((user, pw)) = &self.login {
            let _ = u.set_username(user);
            let _ = u.set_password(Some(pw));
        }
        u.to_string()
    }
}

/// Directly, or through a proxy. [`Route::Direct`] is what every connection did before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Route {
    #[default]
    Direct,
    Socks5(Socks5),
}

impl Route {
    /// `None` or an empty string is [`Route::Direct`].
    pub fn parse(proxy: Option<&str>) -> Result<Self, RouteError> {
        let Some(p) = proxy.map(str::trim).filter(|p| !p.is_empty()) else {
            return Ok(Self::Direct);
        };
        let u = url::Url::parse(p).map_err(|_| RouteError::Unparsed(p.into()))?;
        if !matches!(u.scheme(), "socks5" | "socks5h") {
            return Err(RouteError::Scheme(p.into()));
        }
        let host = u
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| RouteError::Unparsed(p.into()))?;
        let decode = |s: &str| percent_decode_str(s).decode_utf8_lossy().into_owned();
        let login = (!u.username().is_empty()).then(|| {
            (
                decode(u.username()),
                decode(u.password().unwrap_or_default()),
            )
        });
        Ok(Self::Socks5(Socks5 {
            host: host.trim_start_matches('[').trim_end_matches(']').into(),
            port: u.port().unwrap_or(1080),
            login,
        }))
    }

    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct)
    }

    /// Open a TCP stream to `host:port`. Directly, every address `host` resolves to is tried at
    /// once and the first that answers is kept: `.local` names often resolve first to an IPv6
    /// link-local address that never connects.
    pub async fn connect(&self, host: &str, port: u16) -> std::io::Result<Stream> {
        match self {
            Self::Direct => Ok(Box::new(connect_any(host, port).await?)),
            Self::Socks5(p) => {
                let proxy = (p.host.as_str(), p.port);
                let fut = async {
                    match &p.login {
                        None => Socks5Stream::connect(proxy, (host, port)).await,
                        Some((u, pw)) => {
                            Socks5Stream::connect_with_password(proxy, (host, port), u, pw).await
                        }
                    }
                };
                let s = tokio::time::timeout(CONNECT_TIMEOUT, fut)
                    .await
                    .map_err(|_| {
                        std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            format!("the proxy {}:{} didn't answer in time", p.host, p.port),
                        )
                    })?
                    .map_err(|e| {
                        std::io::Error::other(format!(
                            "through the proxy {}:{}: {e}",
                            p.host, p.port
                        ))
                    })?;
                Ok(Box::new(s))
            }
        }
    }

    /// An HTTP client builder that goes this way. Proxied, names resolve at the proxy; direct,
    /// the builder is left as it was.
    pub fn http(&self, b: reqwest::ClientBuilder) -> reqwest::Result<reqwest::ClientBuilder> {
        Ok(match self {
            Self::Direct => b,
            Self::Socks5(p) => b.proxy(reqwest::Proxy::all(p.url())?),
        })
    }

    /// For a library that dials by address itself (the MQTT client): directly, `host:port` as
    /// given; proxied, a listener on this computer's loopback that carries each connection
    /// through the proxy, for as long as the [`Forward`] is kept.
    pub async fn forward(&self, host: &str, port: u16) -> std::io::Result<Forward> {
        if self.is_direct() {
            return Ok(Forward {
                host: host.into(),
                port,
                task: None,
            });
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local: SocketAddr = listener.local_addr()?;
        let (route, target) = (self.clone(), host.to_string());
        let task = tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                let (route, target) = (route.clone(), target.clone());
                tokio::spawn(async move {
                    match route.connect(&target, port).await {
                        Ok(mut out) => {
                            let _ = tokio::io::copy_bidirectional(&mut inbound, &mut out).await;
                        }
                        Err(e) => tracing::debug!("forward to {target}:{port}: {e}"),
                    }
                });
            }
        });
        Ok(Forward {
            host: local.ip().to_string(),
            port: local.port(),
            task: Some(task.abort_handle()),
        })
    }
}

/// A host and the way to it, for clients that open several connections to one place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub route: Route,
}

impl Target {
    pub fn new(host: impl Into<String>, route: Route) -> Self {
        Self {
            host: host.into(),
            route,
        }
    }

    /// Reached directly, as before routes existed.
    pub fn direct(host: impl Into<String>) -> Self {
        Self::new(host, Route::Direct)
    }

    pub async fn connect(&self, port: u16) -> std::io::Result<Stream> {
        self.route.connect(&self.host, port).await
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.host)
    }
}

/// Where to dial for [`Route::forward`]; dropping it closes a proxied forward.
pub struct Forward {
    pub host: String,
    pub port: u16,
    task: Option<tokio::task::AbortHandle>,
}

impl Drop for Forward {
    fn drop(&mut self) {
        if let Some(t) = &self.task {
            t.abort();
        }
    }
}

fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

async fn connect_any(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let addrs: Vec<_> = tokio::net::lookup_host((host, port)).await?.collect();
    let mut set = tokio::task::JoinSet::new();
    for addr in addrs {
        set.spawn(
            async move { tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await },
        );
    }
    let mut last = std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("{host} didn't resolve"),
    );
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(Ok(s))) => {
                s.set_nodelay(true).ok();
                return Ok(s);
            }
            Ok(Ok(Err(e))) => last = e,
            Ok(Err(_)) => {
                last = std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("{host}:{port} didn't answer in time"),
                )
            }
            Err(e) => last = std::io::Error::other(e),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn reads_proxy_urls() {
        assert_eq!(Route::parse(None).unwrap(), Route::Direct);
        assert_eq!(Route::parse(Some("  ")).unwrap(), Route::Direct);
        let Route::Socks5(p) = Route::parse(Some("socks5://jump.example:1081")).unwrap() else {
            panic!()
        };
        assert_eq!(
            (p.host.as_str(), p.port, p.login),
            ("jump.example", 1081, None)
        );
        let Route::Socks5(p) = Route::parse(Some("socks5h://me:p%40ss@127.0.0.1")).unwrap() else {
            panic!()
        };
        assert_eq!(
            (p.port, p.login.clone()),
            (1080, Some(("me".into(), "p@ss".into())))
        );
        assert_eq!(p.url(), "socks5h://me:p%40ss@127.0.0.1:1080");
        assert!(!format!("{p:?}").contains("p@ss"));
        let Route::Socks5(p) = Route::parse(Some("socks5://[::1]:9050")).unwrap() else {
            panic!()
        };
        assert_eq!(host_port(&p.host, p.port), "[::1]:9050");
        assert!(matches!(
            Route::parse(Some("http://proxy:3128")),
            Err(RouteError::Scheme(_))
        ));
        assert!(matches!(Route::parse(Some("jump:1080")), Err(_)));
    }

    #[tokio::test]
    async fn direct_and_forwarded_reach_the_same_place() {
        let echo = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = echo.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = echo.accept().await {
                tokio::spawn(async move {
                    let mut b = [0u8; 4];
                    if s.read_exact(&mut b).await.is_ok() {
                        let _ = s.write_all(&b).await;
                    }
                });
            }
        });
        let mut s = Route::Direct.connect("127.0.0.1", port).await.unwrap();
        s.write_all(b"ping").await.unwrap();
        let mut b = [0u8; 4];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"ping");
        let f = Route::Direct.forward("127.0.0.1", port).await.unwrap();
        assert_eq!((f.host.as_str(), f.port), ("127.0.0.1", port));
    }

    #[tokio::test]
    async fn a_dead_proxy_says_so() {
        let unused = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = unused.local_addr().unwrap().port();
        drop(unused);
        let route = Route::parse(Some(&format!("socks5://127.0.0.1:{port}"))).unwrap();
        let e = route.connect("192.0.2.1", 5021).await.err().unwrap();
        assert!(e.to_string().contains("through the proxy"), "{e}");
    }
}

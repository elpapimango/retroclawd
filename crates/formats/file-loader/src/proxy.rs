//! Which proxy the program's HTTP requests go through (`--proxy`, `[network] proxy`).
//!
//! `system`, the default, is what the rest of the machine uses: `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` when set, else the
//! proxy settings of Windows or macOS. A Windows setup script (PAC) or auto-detection is answered by WinHTTP, one address at a
//! time, which `reqwest` cannot do itself.

use std::sync::RwLock;

use reqwest::blocking::ClientBuilder;

/// The proxy choice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Proxy {
    /// What the environment and the operating system say.
    #[default]
    System,
    /// Connect directly.
    None,
    /// This proxy for every request (`NO_PROXY` still applies).
    Url(String),
}

impl Proxy {
    /// `system`, `none`, or a proxy address (`host:port` or `http://[user:password@]host:port`).
    ///
    /// # Errors
    /// When the text is none of these.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("system") {
            return Ok(Self::System);
        }
        if text.eq_ignore_ascii_case("none") {
            return Ok(Self::None);
        }
        let url = if text.contains("://") {
            text.to_string()
        } else {
            format!("http://{text}")
        };
        let ok = reqwest::Url::parse(&url).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && u.port_or_known_default().is_some()
        }) && (text.contains("://") || text.contains(':'));
        if ok {
            Ok(Self::Url(url))
        } else {
            // the text is not repeated: it may hold a password
            Err("the proxy must be `system`, `none` or an address such as http://proxy.example:8080".into())
        }
    }
}

static CHOICE: RwLock<Proxy> = RwLock::new(Proxy::System);

/// Sets the choice for every client built from now on.
pub fn set(proxy: Proxy) {
    if let Ok(mut slot) = CHOICE.write() {
        *slot = proxy;
    }
}

/// `builder` with the chosen proxy.
///
/// # Errors
/// When the proxy address cannot be used.
pub fn apply(builder: ClientBuilder) -> Result<ClientBuilder, String> {
    let choice = CHOICE.read().map(|c| c.clone()).unwrap_or_default();
    Ok(match choice {
        Proxy::None => builder.no_proxy(),
        Proxy::Url(url) => {
            let proxy = reqwest::Proxy::all(url)
                .map_err(|_| "the proxy address cannot be used".to_string())?;
            builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_env()))
        }
        // `reqwest` reads the environment and the fixed system proxy itself
        Proxy::System if environment_names_a_proxy() => builder,
        Proxy::System => system(builder),
    })
}

fn environment_names_a_proxy() -> bool {
    [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

#[cfg(windows)]
fn system(builder: ClientBuilder) -> ClientBuilder {
    match winhttp::Automatic::read() {
        Some(automatic) => builder.proxy(reqwest::Proxy::custom(move |url| {
            if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
                return None;
            }
            automatic.proxy_for(url.as_str(), url.scheme())
        })),
        None => builder,
    }
}

#[cfg(not(windows))]
fn system(builder: ClientBuilder) -> ClientBuilder {
    builder
}

/// The proxy for `scheme` in a Windows proxy list: `host:port` entries, maybe `scheme=host:port`, separated by `;` or spaces.
#[cfg_attr(not(windows), allow(dead_code))]
fn pick(list: &str, scheme: &str) -> Option<String> {
    let entries = || {
        list.split(|c: char| c == ';' || c.is_whitespace())
            .filter(|e| !e.is_empty())
    };
    let chosen = entries()
        .find_map(|e| e.strip_prefix(scheme).and_then(|r| r.strip_prefix('=')))
        .or_else(|| entries().find(|e| !e.contains('=')))?;
    Some(if chosen.contains("://") {
        chosen.to_string()
    } else {
        format!("http://{chosen}")
    })
}

#[cfg(windows)]
mod winhttp {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
        WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A,
        WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS,
        WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_PROXY_INFO, WinHttpCloseHandle,
        WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen,
    };

    /// The current user's automatic proxy settings.
    pub struct Automatic {
        /// The setup script's address.
        script: Option<Vec<u16>>,
        /// "Automatically detect settings".
        detect: bool,
        /// The fixed proxy, used when neither gives an answer.
        fixed: Option<String>,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Reads and frees a string WinHTTP allocated.
    ///
    /// # Safety
    /// `text` is null or a NUL-terminated string from WinHTTP that is not used afterwards.
    unsafe fn take(text: *mut u16) -> Option<String> {
        if text.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated by the contract above, and freed exactly once.
        unsafe {
            let mut length = 0;
            while *text.add(length) != 0 {
                length += 1;
            }
            let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            GlobalFree(text.cast());
            (!out.is_empty()).then_some(out)
        }
    }

    impl Automatic {
        /// `None` when there is no setup script and no auto-detection: `reqwest` handles the fixed proxy.
        pub fn read() -> Option<Self> {
            // SAFETY: the struct is plain data, filled by the call; its strings are taken once each.
            let (script, detect, fixed) = unsafe {
                let mut config: WINHTTP_CURRENT_USER_IE_PROXY_CONFIG = std::mem::zeroed();
                if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
                    return None;
                }
                drop(take(config.lpszProxyBypass));
                (
                    take(config.lpszAutoConfigUrl),
                    config.fAutoDetect != 0,
                    take(config.lpszProxy),
                )
            };
            (script.is_some() || detect).then(|| Self {
                script: script.map(|s| wide(&s)),
                detect,
                fixed,
            })
        }

        #[cfg(test)]
        pub fn with_script(address: &str) -> Self {
            Self {
                script: Some(wide(address)),
                detect: false,
                fixed: None,
            }
        }

        /// The proxy for `url`, `None` to connect directly.
        pub fn proxy_for(&self, url: &str, scheme: &str) -> Option<String> {
            let url = wide(url);
            // the script first: detection on a network without it takes seconds to fail
            if let Some(script) = &self.script
                && let Some(answer) = ask(&url, Some(script))
            {
                return answer.and_then(|list| super::pick(&list, scheme));
            }
            if self.detect
                && let Some(answer) = ask(&url, None)
            {
                return answer.and_then(|list| super::pick(&list, scheme));
            }
            self.fixed
                .as_deref()
                .and_then(|list| super::pick(list, scheme))
        }
    }

    /// `None`: no answer. `Some(None)`: connect directly. `Some(list)`: these proxies.
    fn ask(url: &[u16], script: Option<&[u16]>) -> Option<Option<String>> {
        // SAFETY: every pointer passed is to a live, NUL-terminated buffer or a local struct; the session is closed and the
        // returned strings are freed once.
        unsafe {
            let session = WinHttpOpen(null(), WINHTTP_ACCESS_TYPE_NO_PROXY, null(), null(), 0);
            if session.is_null() {
                return None;
            }
            let mut options: WINHTTP_AUTOPROXY_OPTIONS = std::mem::zeroed();
            match script {
                Some(script) => {
                    options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
                    options.lpszAutoConfigUrl = script.as_ptr();
                }
                None => {
                    options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
                    options.dwAutoDetectFlags =
                        WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
                }
            }
            options.fAutoLogonIfChallenged = 1;
            let mut info: WINHTTP_PROXY_INFO = std::mem::zeroed();
            info.lpszProxy = null_mut();
            let ok = WinHttpGetProxyForUrl(session, url.as_ptr(), &mut options, &mut info) != 0;
            WinHttpCloseHandle(session);
            if !ok {
                return None;
            }
            drop(take(info.lpszProxyBypass));
            let list = take(info.lpszProxy);
            Some(list.filter(|_| info.dwAccessType == WINHTTP_ACCESS_TYPE_NAMED_PROXY))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setup script served from this computer, evaluated by WinHTTP as the system's would be.
    #[cfg(windows)]
    #[test]
    fn winhttp_answers_from_a_setup_script() {
        use std::io::{Read, Write};

        let script = "function FindProxyForURL(url, host) { \
                      if (host == 'direct.example') return 'DIRECT'; \
                      return 'PROXY pac.example:8123; DIRECT'; }";
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/proxy.pac", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.read(&mut [0; 2048]);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{script}",
                    script.len()
                );
            }
        });
        let automatic = winhttp::Automatic::with_script(&address);
        assert_eq!(
            automatic.proxy_for("https://server.example/", "https"),
            Some("http://pac.example:8123".into())
        );
        assert_eq!(
            automatic.proxy_for("https://direct.example/", "https"),
            None
        );
    }

    #[test]
    fn the_choice_is_system_none_or_an_address() {
        assert_eq!(Proxy::parse("System"), Ok(Proxy::System));
        assert_eq!(Proxy::parse("none"), Ok(Proxy::None));
        assert_eq!(
            Proxy::parse("proxy.example:8080"),
            Ok(Proxy::Url("http://proxy.example:8080".into()))
        );
        assert_eq!(
            Proxy::parse("http://proxy.example"),
            Ok(Proxy::Url("http://proxy.example".into()))
        );
        for bad in ["", "nonsense", "ftp://proxy.example", "http://"] {
            assert!(Proxy::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_windows_proxy_list_gives_the_entry_for_the_scheme() {
        assert_eq!(pick("a:1;b:2", "https"), Some("http://a:1".into()));
        assert_eq!(
            pick("http=a:1;https=b:2", "https"),
            Some("http://b:2".into())
        );
        assert_eq!(pick("http=a:1", "https"), None);
        assert_eq!(pick("", "https"), None);
    }
}

use super::stream::{Conn, Plain};
use super::{Context, Failure, Outcome, tcp};
use serde::Deserialize;
use std::fmt;
use std::path::PathBuf;

/// How to speak TLS to a target.
///
/// The server's certificate is verified, against the system's trusted
/// certificates unless `ca` names others, and has to be valid for the name
/// the probe connects to unless `server_name` gives another.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// Name to ask the server for, and to expect its certificate to carry.
    pub server_name: Option<String>,
    /// PEM file of certificates to trust instead of the system's.
    pub ca: Option<PathBuf>,
    /// Accept any certificate. The connection is still encrypted, but
    /// nothing is known about who is at the other end.
    #[serde(default)]
    pub allow_untrusted: bool,
}

impl Options {
    pub fn validate(&self) -> Result<(), String> {
        if !cfg!(feature = "tls") {
            return Err("tls: this build has no TLS support, use healthcheck-tls".to_string());
        }
        if self.allow_untrusted && self.ca.is_some() {
            return Err("tls: ca has no effect with allow_untrusted".to_string());
        }
        if let Some(ca) = &self.ca {
            super::absolute(ca, "tls: ca")?;
        }
        match &self.server_name {
            Some(name) if !valid_name(name) => Err("tls: invalid server_name".to_string()),
            _ => Ok(()),
        }
    }

    /// Check that `name`, which the probe connects to, will do as the name
    /// to verify when no other is given.
    pub fn validate_for(&self, name: &str) -> Result<(), String> {
        self.validate()?;
        if self.server_name.is_none() && !valid_name(name) {
            return Err(
                "tls: needs a server_name, as the host is not a name a certificate can be for"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Whether `name` is a host name or address a certificate can be for.
fn valid_name(name: &str) -> bool {
    #[cfg(feature = "tls")]
    return rustls::pki_types::ServerName::try_from(name).is_ok();
    #[cfg(not(feature = "tls"))]
    return !name.is_empty();
}

/// `tls: true`, or `tls: {...}` with options.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Setting {
    Enabled(bool),
    Options(Options),
}

impl Setting {
    pub fn options(&self) -> Option<Options> {
        match self {
            Setting::Enabled(false) => None,
            Setting::Enabled(true) => Some(Options::default()),
            Setting::Options(options) => Some(options.clone()),
        }
    }
}

/// A TLS handshake completes on a TCP port: something is listening, speaks
/// TLS, and presents a certificate that verifies.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    #[serde(default = "tcp::localhost")]
    pub host: String,
    pub port: u16,
    pub server_name: Option<String>,
    pub ca: Option<PathBuf>,
    #[serde(default)]
    pub allow_untrusted: bool,
}

impl Tls {
    fn options(&self) -> Options {
        Options {
            server_name: self.server_name.clone(),
            ca: self.ca.clone(),
            allow_untrusted: self.allow_untrusted,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        tcp::validate(&self.host, self.port).map_err(|e| format!("tls: {e}"))?;
        self.options().validate_for(&self.host)
    }

    pub fn run(&self, ctx: &Context) -> Outcome {
        let stream = tcp::connect(&self.host, self.port, ctx)?;
        connect(Plain::Tcp(stream), &self.options(), &self.host, ctx).map(drop)
    }
}

impl fmt::Display for Tls {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "tls {}:{}", self.host, self.port)
    }
}

/// Complete a TLS handshake over `stream`, as a client of `name` (unless
/// the options name another).
#[cfg(not(feature = "tls"))]
pub fn connect(
    _stream: Plain,
    options: &Options,
    _name: &str,
    _ctx: &Context,
) -> Result<Box<dyn Conn>, Failure> {
    // Configs asking for TLS are refused when they are loaded.
    Err(options.validate().err().unwrap_or_default().into())
}

#[cfg(feature = "tls")]
pub use enabled::connect;

#[cfg(feature = "tls")]
mod enabled {
    use super::super::stream::io_error;
    use super::super::within;
    use super::*;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{
        ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme,
        StreamOwned,
    };
    use std::io::{self, Read, Write};
    use std::path::Path;
    use std::sync::Arc;

    /// The *ring* provider, which rustls deprecates as it has no post-quantum key exchange. A
    /// probe only needs to reach the services beside it, and *ring* keeps the build free of a C
    /// toolchain, as aws-lc-rs would not.
    #[allow(deprecated)]
    pub(crate) fn provider() -> Arc<CryptoProvider> {
        Arc::new(rustls::crypto::ring::default_provider())
    }

    /// A connection each of whose reads and writes gets only the time the
    /// probe has left. One read of TLS can take several of the connection
    /// under it, so bounding the TLS read is not enough.
    struct Bounded {
        stream: Plain,
        ctx: Context,
    }

    impl Bounded {
        fn limit(&self) -> io::Result<()> {
            self.stream
                .limit(&self.ctx)
                .map_err(|e| io::Error::new(io::ErrorKind::TimedOut, e))
        }
    }

    impl Read for Bounded {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            loop {
                self.limit()?;
                match self.stream.read(buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    result => return result,
                }
            }
        }
    }

    impl Write for Bounded {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            loop {
                self.limit()?;
                match self.stream.write(buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    result => return result,
                }
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            self.stream.flush()
        }
    }

    impl Conn for StreamOwned<ClientConnection, Bounded> {
        fn limit(&self, ctx: &Context) -> Result<(), String> {
            ctx.remaining().map(drop)
        }
    }

    /// Where distributions keep the certificates they trust. The first that
    /// exists is used. This is deliberately not configurable from the
    /// environment (`SSL_CERT_FILE` and the like), which belongs to the
    /// caller: only the config can change what is trusted.
    /// More than any bundle of certificates is, and little enough to read.
    const MAX_BUNDLE: u64 = 16 * 1024 * 1024;

    const SYSTEM_ROOTS: [&str; 5] = [
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
        "/etc/ssl/ca-bundle.pem",
        "/etc/ssl/cert.pem",
    ];

    /// Complete a TLS handshake over `stream`, as a client of `name` (unless
    /// the options name another).
    pub fn connect(
        stream: Plain,
        options: &Options,
        name: &str,
        ctx: &Context,
    ) -> Result<Box<dyn Conn>, Failure> {
        let mut stream = Bounded { stream, ctx: *ctx };
        // A handshake the peer got wrong, or a certificate that will not
        // do, is an answer. Not being able to try is not.
        let fail = |e: rustls::Error| {
            let reason = format!("tls: {}", describe(&e));
            if peers_doing(&e) {
                Failure::no(reason)
            } else {
                reason.into()
            }
        };
        let setup = |e: rustls::Error| format!("tls: {}", describe(&e));
        let provider = provider();
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(setup)?;
        let config = if options.allow_untrusted {
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Untrusted(provider.clone())))
                .with_no_client_auth()
        } else {
            // Reading the certificates can block, on a FIFO or a dead mount.
            let ca = options.ca.clone();
            let roots = within(ctx, move || trusted(ca.as_deref()))??;
            builder.with_root_certificates(roots).with_no_client_auth()
        };
        let name = options.server_name.as_deref().unwrap_or(name);
        let name = ServerName::try_from(name.to_string())
            .map_err(|_| "tls: invalid server name".to_string())?;
        let mut tls = ClientConnection::new(Arc::new(config), name).map_err(setup)?;

        while tls.is_handshaking() || tls.wants_write() {
            if tls.wants_write() {
                tls.write_tls(&mut stream).map_err(io_error)?;
            } else {
                if tls.read_tls(&mut stream).map_err(io_error)? == 0 {
                    return Err("tls: connection closed during the handshake".into());
                }
                tls.process_new_packets().map_err(fail)?;
            }
        }
        Ok(Box::new(StreamOwned::new(tls, stream)))
    }

    /// The certificates to trust: those in `ca`, or the system's.
    fn trusted(ca: Option<&Path>) -> Result<RootCertStore, String> {
        if let Some(path) = ca {
            // Those named are all to be good: a file with a certificate in
            // it that is not one is not the file that was meant. (What
            // else it holds, a key say, is passed over.)
            let certs = certificates(path, true)?;
            let mut roots = RootCertStore::empty();
            return match roots.add_parsable_certificates(certs) {
                (0, 0) => Err("tls: no trusted certificates found".to_string()),
                (_, 0) => Ok(roots),
                _ => Err(format!("tls: {}: not PEM certificates", path.display())),
            };
        }
        // The system's are wherever this system keeps them: the first
        // place that has any. What is not a certificate among them is
        // passed over, as the system's own tools do.
        SYSTEM_ROOTS
            .iter()
            .filter_map(|path| certificates(Path::new(path), false).ok())
            .find_map(store)
            .ok_or_else(|| "tls: no trusted certificates found".to_string())
    }

    fn store(certs: Vec<CertificateDer<'static>>) -> Option<RootCertStore> {
        let mut roots = RootCertStore::empty();
        let (added, _) = roots.add_parsable_certificates(certs);
        (added > 0).then_some(roots)
    }

    /// The certificates in the PEM file at `path`: a regular file, and not
    /// one of endless length. What is wrong with it is said without
    /// quoting from it.
    fn certificates(path: &Path, strict: bool) -> Result<Vec<CertificateDer<'static>>, String> {
        let at = |what: &str| format!("tls: {}: {what}", path.display());
        let mut pem = Vec::new();
        crate::trust::open_file(path)
            .map_err(|e| at(&e))?
            .take(MAX_BUNDLE + 1)
            .read_to_end(&mut pem)
            .map_err(|e| at(&e.to_string()))?;
        if pem.len() as u64 > MAX_BUNDLE {
            return Err(at("larger than 16MiB"));
        }
        let mut certs = Vec::new();
        for cert in CertificateDer::pem_slice_iter(&pem) {
            match cert {
                Ok(cert) => certs.push(cert),
                Err(_) if strict => return Err(at("not PEM certificates")),
                Err(_) => {}
            }
        }
        Ok(certs)
    }

    /// Whether `error` is of the peer's making: what it sent, or did not.
    /// Anything else went wrong here, and says nothing of the peer.
    fn peers_doing(error: &rustls::Error) -> bool {
        use rustls::Error;
        // A certificate that could not be judged, for want of support here
        // for how it is signed or for something it requires, is not one
        // found wanting.
        if let Error::InvalidCertificate(reason) = error {
            let reason = format!("{reason:?}");
            // (Much of which is told only as "other".)
            return !["Unsupported", "Unhandled", "Other"]
                .iter()
                .any(|unjudged| reason.starts_with(unjudged));
        }
        matches!(
            error,
            Error::NoCertificatesPresented
                | Error::AlertReceived(_)
                | Error::PeerIncompatible(_)
                | Error::PeerMisbehaved(_)
                | Error::InvalidMessage(_)
                | Error::InappropriateMessage { .. }
                | Error::InappropriateHandshakeMessage { .. }
                | Error::DecryptError
                | Error::PeerSentOversizedRecord
        )
    }

    /// Say what went wrong in fixed terms. The errors themselves can carry
    /// what the peer sent, such as the names in its certificate.
    fn describe(error: &rustls::Error) -> &'static str {
        use rustls::Error;
        match error {
            Error::InvalidCertificate(reason) => {
                // Matched by name, as some of these carry details.
                let reason = format!("{reason:?}");
                let is = |name: &str| reason.starts_with(name);
                if is("NotValidForName") {
                    "certificate is not valid for the server name"
                } else if is("Expired") {
                    "certificate has expired"
                } else if is("NotValidYet") {
                    "certificate is not valid yet"
                } else if is("UnknownIssuer") {
                    "certificate is not trusted"
                } else if is("BadSignature") {
                    "certificate signature is not valid"
                } else if is("Revoked") {
                    "certificate has been revoked"
                } else {
                    "certificate is not acceptable"
                }
            }
            Error::NoCertificatesPresented => "the server presented no certificate",
            Error::AlertReceived(_) => "the server refused the handshake",
            Error::PeerIncompatible(_) => "no protocol version or cipher in common",
            Error::InvalidMessage(_)
            | Error::InappropriateMessage { .. }
            | Error::InappropriateHandshakeMessage { .. }
            | Error::PeerMisbehaved(_) => "the peer does not speak TLS as expected",
            _ => "handshake failed",
        }
    }

    #[cfg(test)]
    pub fn describe_for_tests(error: &rustls::Error) -> &'static str {
        describe(error)
    }

    #[cfg(test)]
    pub fn peers_doing_for_tests(error: &rustls::Error) -> bool {
        peers_doing(error)
    }

    /// Accepts whatever certificate it is shown, without asking who issued
    /// it or whom it is for. The server still has to prove it holds the
    /// key of the certificate it presents.
    #[derive(Debug)]
    struct Untrusted(Arc<CryptoProvider>);

    impl ServerCertVerifier for Untrusted {
        fn verify_server_cert(
            &self,
            _: &CertificateDer,
            _: &[CertificateDer],
            _: &ServerName,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer,
            signature: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            let algorithms = &self.0.signature_verification_algorithms;
            verify_tls12_signature(message, cert, signature, algorithms)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer,
            signature: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            let algorithms = &self.0.signature_verification_algorithms;
            verify_tls13_signature(message, cert, signature, algorithms)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn options(yaml: &str) -> Options {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_setting_is_a_switch_or_options() {
        let setting = |yaml: &str| serde_yaml::from_str::<Setting>(yaml).unwrap().options();
        assert_eq!(setting("false"), None);
        assert_eq!(setting("true"), Some(Options::default()));
        assert_eq!(
            setting("{server_name: example.org, allow_untrusted: true}"),
            Some(Options {
                server_name: Some("example.org".into()),
                ca: None,
                allow_untrusted: true,
            })
        );
        assert!(serde_yaml::from_str::<Setting>("{insecure: true}").is_err());
    }

    #[cfg(not(feature = "tls"))]
    #[test]
    fn a_build_without_tls_says_so() {
        let err = options("{}").validate().unwrap_err();
        assert!(err.contains("healthcheck-tls"), "{err}");
        let probe: Tls = serde_yaml::from_str("port: 443").unwrap();
        assert!(probe.validate().unwrap_err().contains("healthcheck-tls"));
    }

    #[cfg(feature = "tls")]
    pub(crate) mod enabled {
        use super::*;
        use rustls::pki_types::pem::PemObject;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer};
        use rustls::{ServerConfig, ServerConnection, StreamOwned};
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::thread;
        use std::time::Duration;

        pub const CA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls/ca.pem");
        const CERT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls/cert.pem");
        const KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls/key.pem");

        /// Serve `response` once over TLS on loopback, as `localhost`.
        pub fn serve(response: &'static [u8]) -> u16 {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let provider = super::super::enabled::provider();
            let config = ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from_pem_file(CERT).unwrap()],
                    PrivateKeyDer::from_pem_file(KEY).unwrap(),
                )
                .unwrap();
            thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let tls = ServerConnection::new(Arc::new(config)).unwrap();
                let mut stream = StreamOwned::new(tls, stream);
                // A client that walks away mid-handshake is part of the tests.
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(n) if n > 0 => request.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let _ = stream.write_all(response);
                stream.conn.send_close_notify();
                let _ = stream.flush();
            });
            port
        }

        /// Complete a handshake, then send `response` a byte of its TLS
        /// record at a time, `pause` apart.
        pub fn trickle(response: &'static [u8], pause: Duration) -> u16 {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let provider = super::super::enabled::provider();
            let config = ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from_pem_file(CERT).unwrap()],
                    PrivateKeyDer::from_pem_file(KEY).unwrap(),
                )
                .unwrap();
            thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut tls = ServerConnection::new(Arc::new(config)).unwrap();
                while tls.is_handshaking() {
                    if tls.complete_io(&mut stream).is_err() {
                        return;
                    }
                }
                tls.writer().write_all(response).unwrap();
                let mut record = Vec::new();
                while tls.wants_write() {
                    tls.write_tls(&mut record).unwrap();
                }
                for byte in record {
                    if stream.write_all(&[byte]).is_err() {
                        return;
                    }
                    thread::sleep(pause);
                }
            });
            port
        }

        fn ctx() -> Context {
            Context::new(false, Duration::from_secs(5))
        }

        fn probe(yaml: &str) -> Tls {
            let probe: Tls = serde_yaml::from_str(yaml).unwrap();
            probe.validate().unwrap();
            probe
        }

        #[test]
        fn verifies_against_a_given_ca() {
            let port = serve(b"");
            assert_eq!(
                probe(&format!("{{port: {port}, ca: {CA}}}")).run(&ctx()),
                Ok(())
            );
            let port = serve(b"");
            let yaml = format!("{{host: localhost, port: {port}, ca: {CA}}}");
            assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        }

        #[test]
        fn refuses_a_certificate_it_cannot_verify() {
            // The system does not trust the test CA, if it trusts any.
            let port = serve(b"");
            let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
            assert!(
                err == "tls: certificate is not trusted"
                    || err == "tls: no trusted certificates found",
                "{err}"
            );

            // Trusted, but not for this name. The names the certificate is
            // for are the peer's to choose, and are not repeated.
            let port = serve(b"");
            let yaml = format!("{{port: {port}, ca: {CA}, server_name: example.org}}");
            let err = probe(&yaml).run(&ctx()).unwrap_err();
            assert_eq!(err, "tls: certificate is not valid for the server name");
        }

        #[test]
        fn accepts_anything_when_told_to() {
            let port = serve(b"");
            let yaml = format!("{{port: {port}, allow_untrusted: true}}");
            assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
            let port = serve(b"");
            let yaml = format!("{{port: {port}, allow_untrusted: true, server_name: example.org}}");
            assert_eq!(probe(&yaml).run(&ctx()), Ok(()));
        }

        #[test]
        fn fails_when_the_peer_does_not_speak_tls() {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            });
            let yaml = format!("{{port: {port}, allow_untrusted: true}}");
            assert_eq!(
                probe(&yaml).run(&ctx()).unwrap_err(),
                "tls: the peer does not speak TLS as expected"
            );
        }

        #[test]
        fn times_out_on_a_silent_peer() {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let short = Context::new(false, Duration::from_millis(100));
            let yaml = format!("{{port: {port}, allow_untrusted: true}}");
            assert_eq!(probe(&yaml).run(&short), Err("timed out".into()));
            drop(listener);
        }

        #[test]
        fn reports_a_bad_ca_file() {
            let port = serve(b"");
            let err = probe(&format!("{{port: {port}, ca: /nonexistent.pem}}"))
                .run(&ctx())
                .unwrap_err();
            assert!(err.starts_with("tls: /nonexistent.pem"), "{err}");
            // A file with no certificates in it.
            let port = serve(b"");
            let err = probe(&format!("{{port: {port}, ca: {KEY}}}"))
                .run(&ctx())
                .unwrap_err();
            assert_eq!(err, "tls: no trusted certificates found");
            // Not a file at all, and one with no end to it.
            for device in ["/dev/null", "/dev/zero"] {
                let port = serve(b"");
                let err = probe(&format!("{{port: {port}, ca: {device}}}"))
                    .run(&ctx())
                    .unwrap_err();
                assert_eq!(err, format!("tls: {device}: not a regular file"));
            }
            // More than any bundle is: read no further than to find that out.
            let dir = tempfile::TempDir::new().unwrap();
            let huge = dir.path().join("huge.pem");
            let file = std::fs::File::create(&huge).unwrap();
            file.set_len(16 * 1024 * 1024 + 1).unwrap();
            let port = serve(b"");
            let err = probe(&format!("{{port: {port}, ca: {}}}", huge.display()))
                .run(&ctx())
                .unwrap_err();
            assert_eq!(err, format!("tls: {}: larger than 16MiB", huge.display()));
            // One that is a certificate and one that only decodes: the
            // file is not what was meant, and is not gone by in part.
            let dir = tempfile::TempDir::new().unwrap();
            let mixed = dir.path().join("mixed.pem");
            let good = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls/ca.pem"));
            let junk = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
            std::fs::write(&mixed, format!("{good}\n{junk}")).unwrap();
            let port = serve(b"");
            let err = probe(&format!("{{port: {port}, ca: {}}}", mixed.display()))
                .run(&ctx())
                .unwrap_err();
            assert_eq!(
                err,
                format!("tls: {}: not PEM certificates", mixed.display())
            );
            // A file that only looks like PEM. Nothing in it is repeated.
            let dir = tempfile::TempDir::new().unwrap();
            let broken = dir.path().join("broken.pem");
            std::fs::write(&broken, "-----BEGIN CERTIFICATE-----\nsecret\n").unwrap();
            let port = serve(b"");
            let err = probe(&format!("{{port: {port}, ca: {}}}", broken.display()))
                .run(&ctx())
                .unwrap_err();
            assert_eq!(
                err,
                format!("tls: {}: not PEM certificates", broken.display())
            );
        }

        /// Run as a child of the test below, with the environment it sets.
        #[test]
        #[ignore = "run by the_environment_cannot_change_what_is_trusted"]
        fn refuses_the_test_ca_whatever_the_environment_says() {
            let port = serve(b"");
            let err = probe(&format!("port: {port}")).run(&ctx()).unwrap_err();
            assert!(
                err == "tls: certificate is not trusted"
                    || err == "tls: no trusted certificates found",
                "{err}"
            );
        }

        #[test]
        fn the_environment_cannot_change_what_is_trusted() {
            // The test CA is offered the way other tools would take it, to
            // a process of its own: the environment of this one is shared
            // with every other test.
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "--ignored",
                    "probe::tls::tests::enabled::refuses_the_test_ca_whatever_the_environment_says",
                ])
                .env("SSL_CERT_FILE", CA)
                .env(
                    "SSL_CERT_DIR",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tls"),
                )
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success(), "{output}");
            assert!(output.contains("1 passed"), "{output}");
        }

        #[test]
        fn a_ca_that_is_not_a_file_is_refused_unread() {
            use std::ffi::CString;
            use std::os::unix::ffi::OsStrExt;
            // A pipe would be waited on for ever, were it opened to read.
            let dir = tempfile::TempDir::new().unwrap();
            let fifo = dir.path().join("ca.pem");
            let cpath = CString::new(fifo.as_os_str().as_bytes()).unwrap();
            // SAFETY: cpath is a valid NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);
            let port = serve(b"");
            let yaml = format!("{{port: {port}, ca: {}}}", fifo.display());
            let failure = probe(&yaml).run(&ctx()).unwrap_err();
            assert_eq!(
                failure,
                format!("tls: {}: not a regular file", fifo.display()).as_str()
            );
        }

        #[test]
        fn describes_failures_in_fixed_terms() {
            use rustls::{AlertDescription, CertificateError, Error};
            let said = |error: Error| super::super::enabled::describe_for_tests(&error);
            assert_eq!(
                said(Error::InvalidCertificate(CertificateError::Expired)),
                "certificate has expired"
            );
            assert_eq!(
                said(Error::InvalidCertificate(CertificateError::UnknownIssuer)),
                "certificate is not trusted"
            );
            assert_eq!(
                said(Error::InvalidCertificate(CertificateError::NotValidForName)),
                "certificate is not valid for the server name"
            );
            assert_eq!(
                said(Error::InvalidCertificate(CertificateError::BadEncoding)),
                "certificate is not acceptable"
            );
            assert_eq!(
                said(Error::AlertReceived(AlertDescription::HandshakeFailure)),
                "the server refused the handshake"
            );
            assert_eq!(said(Error::General("secret".into())), "handshake failed");

            // Only what the peer did is an answer about the peer.
            let peers = |error: Error| super::super::enabled::peers_doing_for_tests(&error);
            assert!(peers(Error::InvalidCertificate(CertificateError::Expired)));
            assert!(peers(Error::AlertReceived(
                AlertDescription::HandshakeFailure
            )));
            assert!(peers(Error::NoCertificatesPresented));
            assert!(peers(Error::InvalidCertificate(
                CertificateError::BadSignature
            )));
            // Not judged, for want of support here, is not found wanting.
            assert!(!peers(Error::InvalidCertificate(
                CertificateError::UnhandledCriticalExtension
            )));
            // As a certificate of a version, or with an extension, that is
            // not understood here is told.
            let other =
                rustls::OtherError(std::sync::Arc::new(std::io::Error::other("unsupported")));
            assert!(!peers(Error::InvalidCertificate(CertificateError::Other(
                other
            ))));
            assert!(!peers(Error::General("secret".into())));
            assert!(!peers(Error::FailedToGetCurrentTime));
            assert!(!peers(Error::FailedToGetRandomBytes));
        }

        #[test]
        fn validates() {
            assert!(options("{}").validate().is_ok());
            assert!(
                options("{ca: /x, allow_untrusted: true}")
                    .validate()
                    .is_err()
            );
            assert!(options("server_name: ''").validate().is_err());
            assert!(options("server_name: \"a\\nb\"").validate().is_err());
            assert!(options("server_name: 'not a name'").validate().is_err());
            assert!(options("ca: relative.pem").validate().is_err());
            assert!(options("ca: \"/a\\0b\"").validate().is_err());
            assert!(options("{}").validate_for("fe80::1%eth0").is_err());
            assert!(
                options("server_name: x.test")
                    .validate_for("fe80::1%eth0")
                    .is_ok()
            );
            assert!(options("{}").validate_for("::1").is_ok());
            let invalid = |yaml: &str| {
                serde_yaml::from_str::<Tls>(yaml)
                    .unwrap()
                    .validate()
                    .is_err()
            };
            assert!(invalid("port: 0"));
            assert!(invalid("{port: 1, ca: /x, allow_untrusted: true}"));
            assert!(!invalid("{port: 1, server_name: example.org}"));
        }
    }
}

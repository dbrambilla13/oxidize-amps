//! The cloud side of the sync: Google sign-in through Supabase in the player's browser, and the
//! `presets` table (`supabase/migrations`). Everything here blocks, so it runs on the sync's
//! thread.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use eframe::egui::ColorImage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::plan::{Push, Row};

const URL: &str = "https://oajeaqrvkdglyzklcvhc.supabase.co";
/// Public by design: it names the project, and the table's rules decide who reads what.
const KEY: &str = "sb_publishable_HxuEYsZseYBZpQ9kHKNegg_rhTYRXcp";
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long the browser may take to come back.
const SIGN_IN_TIME: Duration = Duration::from_secs(300);
const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Oxidize Amps</title>\
<body style='background:#000;color:#fff;font:18px sans-serif;text-align:center;padding-top:20vh'>";

#[derive(Debug, PartialEq)]
pub enum Error {
    /// No connection, or the project is paused or broken: try again later.
    Offline,
    /// The session is over: sign in again.
    SignedOut,
    Cancelled,
    Other(String),
}

/// Who is signed in. The refresh token is a secret: it only ever goes to this file and to
/// Supabase.
#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub user: String,
    pub email: String,
    refresh_token: String,
    #[serde(skip)]
    access_token: String,
    /// Seconds since 1970.
    #[serde(skip)]
    expires: u64,
    /// Where the account's picture is, until it is fetched.
    #[serde(skip)]
    picture: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn random() -> Result<String, Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Other(e.to_string()))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

pub struct Cloud {
    url: String,
    agent: ureq::Agent,
    /// Where the session is kept between runs.
    file: PathBuf,
    pub session: Option<Session>,
}

impl Cloud {
    pub fn new(file: PathBuf) -> Self {
        Self::at(URL.into(), file)
    }

    fn at(url: String, file: PathBuf) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .tls_config(tls)
            .build();
        let session = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        Self {
            url,
            agent: config.into(),
            file,
            session,
        }
    }

    fn keep(&mut self, session: Session) {
        if let Ok(text) = serde_json::to_string(&session) {
            let _ = write_private(&self.file, &text);
        }
        self.session = Some(session);
    }

    fn forget(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        self.session = None;
    }

    /// Open the browser on Google's page and wait for it to come back to this computer with a
    /// code, which only this run of the app can exchange for a session (PKCE).
    pub fn sign_in(
        &mut self,
        open: impl FnOnce(&str) -> std::io::Result<()>,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let io = |e: std::io::Error| Error::Other(e.to_string());
        let listener = TcpListener::bind("127.0.0.1:0").map_err(io)?;
        listener.set_nonblocking(true).map_err(io)?;
        let port = listener.local_addr().map_err(io)?.port();
        let verifier = random()?;
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        open(&format!(
            "{}/auth/v1/authorize?provider=google&redirect_to=http%3A%2F%2F127.0.0.1%3A{port}%2Fcallback\
             &code_challenge={challenge}&code_challenge_method=s256",
            self.url
        ))
        .map_err(io)?;
        let code = wait_for_code(&listener, cancel)?;
        self.token(
            "pkce",
            json!({"auth_code": code, "code_verifier": verifier}),
        )
    }

    fn token(&mut self, grant: &str, body: Value) -> Result<(), Error> {
        let answer = self
            .agent
            .post(format!("{}/auth/v1/token?grant_type={grant}", self.url))
            .header("apikey", KEY)
            .send_json(body);
        let v = read(answer)?;
        let text = |v: &Value| v.as_str().map(str::to_string);
        let session = (|| {
            Some(Session {
                user: text(&v["user"]["id"])?,
                email: text(&v["user"]["email"]).unwrap_or_default(),
                refresh_token: text(&v["refresh_token"])?,
                access_token: text(&v["access_token"])?,
                expires: now() + v["expires_in"].as_u64()?,
                picture: text(&v["user"]["user_metadata"]["avatar_url"]),
            })
        })();
        self.keep(session.ok_or_else(|| Error::Other("unexpected answer".into()))?);
        Ok(())
    }

    /// The account's picture, once per token. Without it the app shows the initial.
    pub fn picture(&mut self) -> Option<ColorImage> {
        let url = self.session.as_mut()?.picture.take()?;
        if !from_google(&url) {
            return None;
        }
        let mut answer = self.agent.get(url).call().ok()?;
        let bytes = answer.body_mut().with_config().limit(1 << 20);
        picture_from(&bytes.read_to_vec().ok()?)
    }

    /// A token good for the next request.
    fn access(&mut self) -> Result<String, Error> {
        let s = self.session.as_ref().ok_or(Error::SignedOut)?;
        if s.expires < now() + 60 {
            let body = json!({"refresh_token": s.refresh_token});
            // Refused, not unreachable: the session was ended elsewhere.
            self.token("refresh_token", body).map_err(|e| match e {
                Error::Offline => Error::Offline,
                _ => {
                    self.forget();
                    Error::SignedOut
                }
            })?;
        }
        let s = self.session.as_ref().ok_or(Error::SignedOut)?;
        Ok(s.access_token.clone())
    }

    /// End the session here; other computers stay signed in.
    pub fn sign_out(&mut self) {
        if let Ok(token) = self.access() {
            let _ = self
                .agent
                .post(format!("{}/auth/v1/logout?scope=local", self.url))
                .header("apikey", KEY)
                .header("Authorization", format!("Bearer {token}"))
                .send_empty();
        }
        self.forget();
    }

    /// Every preset of the player, deleted ones too.
    pub fn rows(&mut self) -> Result<Vec<Row>, Error> {
        let token = self.access()?;
        // shortcut: the server answers at most 1000 rows; page through them if deleted presets
        // ever get that many (newest first, so the ones in use come).
        let answer = self
            .agent
            .get(format!(
                "{}/rest/v1/presets?select=id,bank,slot,content,deleted,rev&order=deleted,updated_at.desc",
                self.url
            ))
            .header("apikey", KEY)
            .header("Authorization", format!("Bearer {token}"))
            .call();
        serde_json::from_value(read(answer)?).map_err(|e| Error::Other(e.to_string()))
    }

    /// Send one change. `false` when the cloud has a newer revision than the one it replaces.
    pub fn push(&mut self, p: &Push) -> Result<bool, Error> {
        let token = self.access()?;
        let mut body = json!({
            "bank": p.place.0, "slot": p.place.1, "content": p.content, "deleted": p.deleted
        });
        let table = format!("{}/rest/v1/presets", self.url);
        let request = match p.base {
            None => {
                body["id"] = json!(p.id);
                self.agent.post(format!("{table}?select=rev"))
            }
            Some(rev) => {
                body["rev"] = json!(rev + 1);
                self.agent
                    .patch(format!("{table}?id=eq.{}&rev=eq.{rev}&select=rev", p.id))
            }
        };
        let answer = request
            .header("apikey", KEY)
            .header("Authorization", format!("Bearer {token}"))
            .header("Prefer", "return=representation")
            .send_json(body);
        if matches!(&answer, Ok(r) if r.status() == 409) {
            return Ok(false);
        }
        Ok(read(answer)?
            .as_array()
            .is_some_and(|rows| !rows.is_empty()))
    }
}

/// The address comes from the account's data: fetch it only from Google.
fn from_google(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| host.ends_with(".googleusercontent.com"))
}

fn picture_from(bytes: &[u8]) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

fn read(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Error> {
    let mut answer = answer.map_err(|_| Error::Offline)?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().read_json::<Value>();
    match status {
        200..=299 => body.map_err(|_| Error::Offline),
        401 => Err(Error::SignedOut),
        // A paused project answers 540, one coming back 5xx.
        429 | 500.. => Err(Error::Offline),
        _ => {
            let body = body.unwrap_or_default();
            let why = ["message", "msg", "error_description"]
                .iter()
                .find_map(|k| body[k].as_str());
            Err(Error::Other(
                why.map_or_else(|| format!("error {status}"), str::to_string),
            ))
        }
    }
}

/// Answer the browser until it brings the code. Anything else that knocks gets a 404.
fn wait_for_code(listener: &TcpListener, cancel: &AtomicBool) -> Result<String, Error> {
    let until = Instant::now() + SIGN_IN_TIME;
    while Instant::now() < until && !cancel.load(Ordering::Relaxed) {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(Error::Other(e.to_string())),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buffer = [0; 4096];
        let n = stream.read(&mut buffer).unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..n]);
        let query = request
            .strip_prefix("GET /callback")
            .and_then(|r| r.split_whitespace().next());
        let find = |key: &str| {
            query?
                .trim_start_matches('?')
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
                .map(str::to_string)
        };
        let (status, text, result) = match (find("code"), find("error")) {
            (Some(code), _) => (
                "200 OK",
                "You are signed in. You can close this page and go back to Oxidize Amps.",
                Some(Ok(code)),
            ),
            (None, Some(_)) => (
                "200 OK",
                "Sign-in did not work. Close this page and try again in Oxidize Amps.",
                Some(Err(Error::Other("Google refused the sign-in".into()))),
            ),
            _ => ("404 Not Found", "", None),
        };
        let page = format!("{DONE_PAGE}{text}");
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        if let Some(result) = result {
            return result;
        }
    }
    Err(Error::Cancelled)
}

/// Write a file only this user can read.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // On Windows the player's AppData is already closed to other users.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&tmp)?.write_all(text.as_bytes())?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;
    use std::sync::mpsc;

    /// A server that gives `answers` in turn and reports each request.
    fn server(answers: Vec<(u16, Value)>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_millis(200)))
                    .unwrap();
                let (mut seen, mut chunk) = (Vec::new(), [0; 4096]);
                while let Ok(n @ 1..) = s.read(&mut chunk) {
                    seen.extend_from_slice(&chunk[..n]);
                }
                let _ = tx.send(String::from_utf8_lossy(&seen).into_owned());
                let body = body.to_string();
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (url, rx)
    }

    fn session_file(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("oxidize-sync-{name}-{}", std::process::id()))
            .join("session.json")
    }

    fn token(refresh: &str) -> Value {
        json!({"access_token": "acc", "refresh_token": refresh, "expires_in": 3600,
               "user": {"id": "u1", "email": "player@example.com"}})
    }

    #[test]
    fn the_picture_comes_from_google_as_jpeg_or_png() {
        assert!(from_google("https://lh3.googleusercontent.com/a/x=s96-c"));
        for url in [
            "http://lh3.googleusercontent.com/a",
            "https://example.com/.googleusercontent.com",
            "https://x.googleusercontent.com@example.com/a",
            "https://x.googleusercontent.com:1@example.com",
        ] {
            assert!(!from_google(url), "{url}");
        }
        for format in [image::ImageFormat::Jpeg, image::ImageFormat::Png] {
            let mut file = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(4, 3)
                .write_to(&mut file, format)
                .unwrap();
            assert_eq!(picture_from(file.get_ref()).unwrap().size, [4, 3]);
        }
        assert!(picture_from(b"<html>").is_none());
    }

    #[test]
    fn sign_in_push_and_refresh() {
        let file = session_file("flow");
        let (url, seen) = server(vec![
            (200, token("r1")),
            (201, json!([{"rev": 1}])),
            (200, json!([])),
            (409, json!({"message": "duplicate key"})),
        ]);
        let mut cloud = Cloud::at(url.clone(), file.clone());
        let browser = |page: &str| {
            assert!(
                page.contains("provider=google") && page.contains("code_challenge_method=s256")
            );
            let port = page.split("127.0.0.1%3A").nth(1).unwrap();
            let port: u16 = port.split('%').next().unwrap().parse().unwrap();
            std::thread::spawn(move || {
                for path in ["/favicon.ico", "/callback?code=abc"] {
                    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    write!(s, "GET {path} HTTP/1.1\r\n\r\n").unwrap();
                    let mut answer = String::new();
                    let _ = s.read_to_string(&mut answer);
                }
            });
            Ok(())
        };
        assert_eq!(cloud.sign_in(browser, &AtomicBool::new(false)), Ok(()));
        let request = seen.recv().unwrap();
        assert!(request.starts_with("POST /auth/v1/token?grant_type=pkce"));
        assert!(request.contains(r#""auth_code": "abc""#));

        let content = json!({"version": 1, "name": "x", "grid": "g1;1;io;-"});
        let mut push = Push {
            id: "p1".into(),
            place: (0, 2),
            content: serde_json::from_value(content).unwrap(),
            deleted: false,
            base: None,
        };
        assert_eq!(cloud.push(&push), Ok(true));
        assert!(
            seen.recv()
                .unwrap()
                .to_lowercase()
                .contains("authorization: bearer acc")
        );
        // A stale save: no row matched, or the preset is already there.
        push.base = Some(4);
        assert_eq!(cloud.push(&push), Ok(false));
        let request = seen.recv().unwrap();
        assert!(request.starts_with("PATCH /rest/v1/presets?id=eq.p1&rev=eq.4"));
        assert!(request.contains(r#""rev": 5"#));
        push.base = None;
        assert_eq!(cloud.push(&push), Ok(false));

        // The next run starts from the file, which holds no access token and is private.
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("r1") && !text.contains("acc\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let (url, seen) = server(vec![(200, token("r2")), (540, json!({}))]);
        let mut cloud = Cloud::at(url, file.clone());
        assert_eq!(
            cloud.rows().unwrap_err(),
            Error::Offline,
            "a paused project"
        );
        assert!(seen.recv().unwrap().contains(r#""refresh_token": "r1""#));
        assert!(std::fs::read_to_string(&file).unwrap().contains("r2"));
        // A refused refresh ends the session; no connection does not.
        let mut cloud = Cloud::at("http://127.0.0.1:1".into(), file.clone());
        assert_eq!(cloud.rows().unwrap_err(), Error::Offline);
        assert!(file.exists());
        let (url, _seen) = server(vec![(400, json!({"msg": "Invalid Refresh Token"}))]);
        let mut cloud = Cloud::at(url, file.clone());
        assert_eq!(cloud.rows().unwrap_err(), Error::SignedOut);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}

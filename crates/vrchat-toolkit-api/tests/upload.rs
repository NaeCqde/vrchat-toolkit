//! [`VrchatApi::upload_file`] against a fake API on the loopback interface: the order of the
//! calls, what each storage PUT carries, the ETags that go back in `finish`, and the errors a
//! source that fails or ends too soon comes back as.
//!
//! Every test talks to a `TcpListener` of its own on `127.0.0.1`; nothing goes out to the
//! network, and the bytes are tiny (`part_size` is a handful of them) so the multipart path
//! needs no hundred megabytes.

use bytes::Bytes;
use futures_core::Stream;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use vrchat_toolkit_api::{Upload, UploadError, VrchatApi};

/// One scripted answer: `"METHOD /path?query"`, a status, headers and a body.
#[derive(Debug, Clone)]
struct Route {
    request: String,
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

/// One request the fake server received.
#[derive(Debug, Clone)]
struct Hit {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Hit {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The body as JSON (an empty body is `null`).
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

/// A fake API on `127.0.0.1`: answers by route, and records what arrived.
struct Server {
    base_url: String,
    hits: Arc<Mutex<Vec<Hit>>>,
    routes: Arc<Mutex<Vec<Route>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port on the loopback interface");
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let routes = Arc::new(Mutex::new(Vec::new()));
        let server_hits = Arc::clone(&hits);
        let server_routes = Arc::clone(&routes);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let _ = answer(stream, &server_hits, &server_routes);
            }
        });
        Self {
            base_url,
            hits,
            routes,
        }
    }

    /// Answers `method path` with `body` and a 200.
    fn ok(&self, request: &str, body: impl Into<String>) -> &Self {
        self.route(request, 200, body)
    }

    /// Answers `method path` with `body` and a 200, plus these response headers.
    fn ok_with(&self, request: &str, headers: &[(&str, &str)], body: impl Into<String>) -> &Self {
        self.route_with(request, 200, headers, body)
    }

    fn route(&self, request: &str, status: u16, body: impl Into<String>) -> &Self {
        self.route_with(request, status, &[], body)
    }

    fn route_with(
        &self,
        request: &str,
        status: u16,
        headers: &[(&str, &str)],
        body: impl Into<String>,
    ) -> &Self {
        self.routes.lock().unwrap().push(Route {
            request: request.to_string(),
            status,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                .collect(),
            body: body.into(),
        });
        self
    }

    /// A client for this server, with no VRChat waits (the base URL is not VRChat's).
    fn client(&self) -> vrchat_toolkit_api::Client {
        vrchat_toolkit_api::builder()
            .base_url(self.base_url())
            .quiet()
            .build()
    }

    fn base_url(&self) -> String {
        self.base_url.clone()
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }

    /// The requests that went to these paths, in order.
    fn paths(&self) -> Vec<String> {
        self.hits()
            .into_iter()
            .map(|hit| format!("{} {}", hit.method, hit.path))
            .collect()
    }

    /// The one request that arrived at `method path`.
    fn hit(&self, request: &str) -> Hit {
        let hits = self.hits();
        let mut matching = hits
            .iter()
            .filter(|hit| format!("{} {}", hit.method, hit.path) == request)
            .cloned()
            .collect::<Vec<Hit>>();
        assert_eq!(matching.len(), 1, "one {request}: {hits:?}");
        matching.remove(0)
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Unknown",
    }
}

fn answer(
    mut stream: TcpStream,
    hits: &Mutex<Vec<Hit>>,
    routes: &Mutex<Vec<Route>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    // The head, byte by byte (small requests only).
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        head.push(byte[0]);
        if head.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split_whitespace();
    let method = request.next().unwrap_or_default().to_string();
    let path = request.next().unwrap_or_default().to_string();
    let headers: Vec<(String, String)> = lines
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        stream.read_exact(&mut body)?;
    }
    hits.lock().unwrap().push(Hit {
        method: method.clone(),
        path: path.clone(),
        headers,
        body,
    });
    let route = routes
        .lock()
        .unwrap()
        .iter()
        .find(|route| route.request == format!("{method} {path}"))
        .cloned();
    let (status, extra, body) = match route {
        Some(route) => (route.status, route.headers, route.body),
        None => (
            404,
            Vec::new(),
            String::from("{\"error\":\"no such route\"}"),
        ),
    };
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        status,
        reason(status),
        body.len()
    );
    for (name, value) in extra {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(body.as_bytes());
    stream.write_all(&out)?;
    stream.flush()
}

/// A stream of `Bytes` that fails in the middle when it is asked to.
struct Chunks {
    items: std::vec::IntoIter<Result<Bytes, Boom>>,
}

impl Stream for Chunks {
    type Item = Result<Bytes, Boom>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.items.next())
    }
}

/// The error the source gives when a test wants it to fail.
#[derive(Debug, PartialEq, Eq)]
struct Boom(&'static str);

impl std::fmt::Display for Boom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// `bytes`, in chunks of `size`, as a source would hand them over.
fn chunks(bytes: &[u8], size: usize) -> Chunks {
    let items: Vec<Result<Bytes, Boom>> = bytes
        .chunks(size)
        .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
        .collect();
    Chunks {
        items: items.into_iter(),
    }
}

/// `bytes`, then an error.
fn chunks_then_boom(bytes: &[u8], size: usize, message: &'static str) -> Chunks {
    let mut items: Vec<Result<Bytes, Boom>> = bytes
        .chunks(size)
        .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
        .collect();
    items.push(Err(Boom(message)));
    Chunks {
        items: items.into_iter(),
    }
}

/// The MD5 of `bytes` as the API wants it (base64).
fn md5(bytes: &[u8]) -> String {
    use base64::Engine as _;
    use md5::Digest as _;
    let mut hasher = md5::Md5::new();
    hasher.update(bytes);
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

/// One `FileVersion`, with the status of the content and of the signature spelled out.
fn version(number: u32, content: &str, signature: &str, category: &str) -> Value {
    json!({
        "version": number,
        "status": "waiting",
        "createdAt": "2026-12-06T00:00:00Z",
        "file": {
            "status": content,
            "category": category,
            "fileName": "file",
            "sizeInBytes": 0,
            "url": null,
        },
        "signature": {
            "status": signature,
            "category": category,
            "fileName": "signature",
            "sizeInBytes": 0,
            "url": null,
        },
    })
}

/// A `File` record with these versions.
fn file(versions: Vec<Value>) -> Value {
    json!({
        "id": "file_1",
        "name": "Avatar - x",
        "ownerId": "usr_1",
        "mimeType": "application/x-avatar",
        "extension": ".vrca",
        "tags": [],
        "versions": versions,
        "createdAt": "2026-12-06T00:00:00Z",
        "updatedAt": "2026-12-06T00:00:00Z",
    })
}

/// The record `POST /file` answers with: no version yet.
fn created() -> Value {
    json!({
        "id": "file_1",
        "name": "Avatar - x",
        "mimeType": "application/x-avatar",
        "extension": ".vrca",
        "versions": [],
    })
}

/// The routes that make the content of version 1 arrive, up to and including the last `GET`.
///
/// `category` is what the API says the storage does with it (`simple` / `multipart`), and
/// `content` is the version's content status (the signature's is always `waiting`).
fn content_routes(server: &Server, category: &str, content: &str) {
    server.ok("POST /file", created().to_string()).ok(
        "POST /file/file_1",
        file(vec![version(1, content, "waiting", category)]).to_string(),
    );
}

/// The `GET /file/{id}` an upload ends with.
fn finished(server: &Server) {
    server.ok(
        "GET /file/file_1",
        file(vec![version(1, "complete", "complete", "simple")]).to_string(),
    );
}

#[tokio::test]
async fn a_storage_that_answers_500_is_not_tried_again() {
    let server = Server::start();
    content_routes(&server, "simple", "waiting");
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start",
            json!({ "url": format!("{server_url}/storage/content") }).to_string(),
        )
        .route("PUT /storage/content", 500, "");

    let content = b"the bundle bytes".to_vec();
    let data = content.clone();
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_extension(".vrca");
    let error = {
        let mut source = || chunks(&data, 5);
        server
            .client()
            .upload_file(&upload, &mut source)
            .await
            .expect_err("a 500 from the storage is an error")
    };

    // The URL is signed for one request: a second attempt would be a different upload, so the
    // storage PUT is not retried (this is what `Request::once` is for).
    assert_eq!(
        server.paths(),
        [
            "POST /file",
            "POST /file/file_1",
            "PUT /file/file_1/1/file/start",
            "PUT /storage/content",
        ],
        "the signed URL is used once"
    );
    assert!(matches!(error, UploadError::Client(_)), "{error:?}");
}

#[tokio::test]
async fn a_simple_upload_is_one_put_and_a_finish_without_a_body() {
    let server = Server::start();
    content_routes(&server, "simple", "waiting");
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start",
            json!({ "url": format!("{server_url}/storage/content") }).to_string(),
        )
        .ok_with(
            "PUT /storage/content",
            &[("ETag", "\"content\"")],
            String::new(),
        )
        .ok("PUT /file/file_1/1/file/finish", "{}");
    finished(&server);

    let content = b"the bundle bytes".to_vec();
    let mut calls = 0;
    let data = content.clone();
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_extension(".vrca");
    let file = {
        let mut source = || {
            calls += 1;
            chunks(&data, 5)
        };
        server
            .client()
            .upload_file(&upload, &mut source)
            .await
            .expect("the upload goes through")
    };
    assert_eq!(calls, 2, "the source is read twice: to hash, then to send");

    assert_eq!(file.id, "file_1");
    assert_eq!(
        server.paths(),
        [
            "POST /file",
            "POST /file/file_1",
            "PUT /file/file_1/1/file/start",
            "PUT /storage/content",
            "PUT /file/file_1/1/file/finish",
            "GET /file/file_1",
        ],
        "no part, and the signature is not uploaded: the version does not wait for it"
    );

    let put = server.hit("PUT /storage/content");
    assert_eq!(put.body, content, "the whole content in one PUT");
    assert_eq!(put.header("content-type"), Some("application/x-avatar"));
    assert_eq!(
        put.header("content-md5"),
        Some(md5(&content).as_str()),
        "the MD5 of the content, base64"
    );

    let len = server.hit("PUT /file/file_1/1/file/start");
    assert_eq!(len.body, b"", "start carries nothing");

    let finish = server.hit("PUT /file/file_1/1/file/finish");
    assert_eq!(finish.body, b"", "one PUT of everything: no ETags to send");

    let created_version = server.hit("POST /file/file_1");
    assert_eq!(
        created_version.json(),
        json!({
            "signatureMd5": md5(b""),
            "signatureSizeInBytes": 0,
            "fileMd5": md5(&content),
            "fileSizeInBytes": content.len(),
        }),
        "the hashes come before the bytes"
    );
}

#[tokio::test]
async fn a_multipart_upload_sends_the_parts_in_order_and_forwards_their_etags() {
    let server = Server::start();
    content_routes(&server, "multipart", "waiting");
    let server_url = server.base_url();
    for part in 1..=3 {
        server
            .ok(
                &format!("PUT /file/file_1/1/file/start?partNumber={part}"),
                json!({ "url": format!("{server_url}/storage/part{part}") }).to_string(),
            )
            .ok_with(
                &format!("PUT /storage/part{part}"),
                &[("ETag", &format!("\"etag{part}\""))],
                String::new(),
            );
    }
    server.ok("PUT /file/file_1/1/file/finish", "{}");
    finished(&server);

    let content = b"0123456789".to_vec();
    let mut calls = 0;
    let data = content.clone();
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_part_size(4);
    {
        let mut source = || {
            calls += 1;
            chunks(&data, 3)
        };
        server
            .client()
            .upload_file(&upload, &mut source)
            .await
            .expect("the upload goes through");
    }
    assert_eq!(calls, 2, "the source is read twice: to hash, then to send");

    let puts: Vec<Hit> = server
        .hits()
        .into_iter()
        .filter(|hit| hit.path.starts_with("/storage/"))
        .collect();
    assert_eq!(
        puts.iter().map(|hit| hit.path.as_str()).collect::<Vec<_>>(),
        ["/storage/part1", "/storage/part2", "/storage/part3"],
        "one PUT per part, in order"
    );
    assert_eq!(puts[0].body, b"0123".to_vec());
    assert_eq!(puts[1].body, b"4567".to_vec());
    assert_eq!(
        puts[2].body,
        b"89".to_vec(),
        "the last part takes what is left"
    );
    assert_eq!(
        puts[2].header("content-md5"),
        Some(md5(b"89").as_str()),
        "each part carries the MD5 of itself"
    );

    let finish = server.hit("PUT /file/file_1/1/file/finish");
    assert_eq!(
        finish.json(),
        json!({ "etags": ["\"etag1\"", "\"etag2\"", "\"etag3\""] }),
        "the ETags go back in the order the parts were sent"
    );
}

#[tokio::test]
async fn a_size_that_divides_exactly_has_no_trailing_part() {
    let server = Server::start();
    content_routes(&server, "multipart", "waiting");
    let server_url = server.base_url();
    for part in 1..=2 {
        server
            .ok(
                &format!("PUT /file/file_1/1/file/start?partNumber={part}"),
                json!({ "url": format!("{server_url}/storage/part{part}") }).to_string(),
            )
            .ok_with(
                &format!("PUT /storage/part{part}"),
                &[("ETag", &format!("\"etag{part}\""))],
                String::new(),
            );
    }
    server.ok("PUT /file/file_1/1/file/finish", "{}");
    finished(&server);

    let content = b"01234567".to_vec();
    let data = content.clone();
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_part_size(4);
    let mut source = || chunks(&data, 4);
    server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect("the upload goes through");

    let paths = server.paths();
    assert!(
        !paths.iter().any(|path| path.contains("partNumber=3")),
        "8 bytes in parts of 4 is two parts: {paths:?}"
    );
    assert_eq!(
        server.hit("PUT /file/file_1/1/file/finish").json(),
        json!({ "etags": ["\"etag1\"", "\"etag2\""] })
    );
}

#[tokio::test]
async fn the_signature_goes_up_only_when_the_api_asks_for_it() {
    let server = Server::start();
    content_routes(&server, "simple", "waiting");
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start",
            json!({ "url": format!("{server_url}/storage/content") }).to_string(),
        )
        .ok("PUT /storage/content", "")
        .ok("PUT /file/file_1/1/file/finish", "{}")
        .ok(
            "PUT /file/file_1/1/signature/start",
            json!({ "url": format!("{server_url}/storage/signature") }).to_string(),
        )
        .ok("PUT /storage/signature", "")
        .ok("PUT /file/file_1/1/signature/finish", "{}");
    finished(&server);

    let signature = b"the signature".to_vec();
    let content = b"the bundle bytes".to_vec();
    let data = content.clone();
    let upload =
        Upload::new("Avatar - x", "application/x-avatar").with_signature(signature.clone());
    let mut source = || chunks(&data, 4);
    server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect("the upload goes through");

    assert_eq!(
        server.paths(),
        [
            "POST /file",
            "POST /file/file_1",
            "PUT /file/file_1/1/file/start",
            "PUT /storage/content",
            "PUT /file/file_1/1/file/finish",
            "PUT /file/file_1/1/signature/start",
            "PUT /storage/signature",
            "PUT /file/file_1/1/signature/finish",
            "GET /file/file_1",
        ],
        "the content first, then the signature the version waits for"
    );
    let put = server.hit("PUT /storage/signature");
    assert_eq!(put.body, signature, "the signature itself");
    assert_eq!(put.header("content-md5"), Some(md5(&signature).as_str()));
    assert_eq!(
        server.hit("POST /file/file_1").json(),
        json!({
            "signatureMd5": md5(&signature),
            "signatureSizeInBytes": signature.len(),
            "fileMd5": md5(&content),
            "fileSizeInBytes": content.len(),
        })
    );
    assert_eq!(
        server.hit("PUT /file/file_1/1/signature/finish").body,
        b"",
        "one PUT of the signature: no ETags"
    );
}

#[tokio::test]
async fn a_signature_the_version_does_not_wait_for_is_not_uploaded() {
    let server = Server::start();
    server.ok("POST /file", created().to_string()).ok(
        "POST /file/file_1",
        file(vec![version(1, "waiting", "complete", "simple")]).to_string(),
    );
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start",
            json!({ "url": format!("{server_url}/storage/content") }).to_string(),
        )
        .ok("PUT /storage/content", "")
        .ok("PUT /file/file_1/1/file/finish", "{}");
    finished(&server);

    let data = b"the bundle bytes".to_vec();
    let upload =
        Upload::new("Avatar - x", "application/x-avatar").with_signature(b"a signature".to_vec());
    let mut source = || chunks(&data, 4);
    server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect("the upload goes through");

    let paths = server.paths();
    assert!(
        !paths.iter().any(|path| path.contains("/signature/")),
        "the API is not waiting for a signature: {paths:?}"
    );
}

#[tokio::test]
async fn a_stream_error_is_the_error() {
    let server = Server::start();
    server.ok("POST /file", created().to_string());

    let upload = Upload::new("Avatar - x", "application/x-avatar");
    let mut source = || chunks_then_boom(b"the bundle", 4, "the disk went away");
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("the source failed");
    match &error {
        UploadError::Stream(message) => assert_eq!(message, "the disk went away"),
        other => panic!("a source that failed is a stream error, not {other:?}"),
    }
    assert_eq!(
        server.paths(),
        ["POST /file"],
        "the version is not made when the content cannot be hashed"
    );
}

#[tokio::test]
async fn a_stream_error_on_the_send_pass_is_the_error() {
    let server = Server::start();
    content_routes(&server, "multipart", "waiting");
    let server_url = server.base_url();
    server.ok(
        "PUT /file/file_1/1/file/start?partNumber=1",
        json!({ "url": format!("{server_url}/storage/part1") }).to_string(),
    );
    server.ok_with("PUT /storage/part1", &[("ETag", "\"etag1\"")], "");

    let mut pass = 0;
    let mut source = || {
        pass += 1;
        if pass == 1 {
            // The hash pass is fine: it sees the whole content.
            chunks(b"0123456789", 3)
        } else {
            chunks_then_boom(b"0123", 3, "the disk went away mid-way")
        }
    };
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_part_size(4);
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("the second pass fails");
    match &error {
        UploadError::Stream(message) => assert_eq!(message, "the disk went away mid-way"),
        other => panic!("a source that failed is a stream error, not {other:?}"),
    }
    assert_eq!(
        server.paths(),
        [
            "POST /file",
            "POST /file/file_1",
            "PUT /file/file_1/1/file/start?partNumber=1",
            "PUT /storage/part1",
        ],
        "the first part went up, the second never came"
    );
}

#[tokio::test]
async fn content_that_changed_between_the_two_passes_is_a_stream_error() {
    let server = Server::start();
    content_routes(&server, "simple", "waiting");

    let mut pass = 0;
    let mut source = || {
        pass += 1;
        if pass == 1 {
            chunks(b"0123456789", 4)
        } else {
            // The same length, different bytes: the hash that the version was made with is
            // not the hash of what would go up.
            chunks(b"012345678X", 4)
        }
    };
    let upload = Upload::new("Avatar - x", "application/x-avatar");
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("the file changed between the two passes");
    match &error {
        UploadError::Stream(message) => {
            assert!(message.contains("second pass"), "{message}")
        }
        other => panic!("a changed file is a stream error, not {other:?}"),
    }
    assert_eq!(
        server.paths(),
        ["POST /file", "POST /file/file_1"],
        "nothing is PUT or finished when the bytes are not the hashed ones"
    );
}

#[tokio::test]
async fn an_empty_source_is_an_error() {
    let server = Server::start();
    server.ok("POST /file", created().to_string());

    let upload = Upload::new("Avatar - x", "application/x-avatar");
    let mut source = || chunks(b"", 4);
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("an empty file is not an upload");
    match &error {
        UploadError::Upload(message) => assert!(message.contains("no bytes"), "{message}"),
        other => panic!("an empty source is an upload error, not {other:?}"),
    }
    assert_eq!(server.paths(), ["POST /file"]);
}

#[tokio::test]
async fn a_part_without_an_etag_is_an_error() {
    let server = Server::start();
    content_routes(&server, "multipart", "waiting");
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start?partNumber=1",
            json!({ "url": format!("{server_url}/storage/part1") }).to_string(),
        )
        .ok("PUT /storage/part1", "");

    let data = b"01234567".to_vec();
    let upload = Upload::new("Avatar - x", "application/x-avatar").with_part_size(4);
    let mut source = || chunks(&data, 4);
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("a part without an ETag cannot be put together");
    match &error {
        UploadError::Upload(message) => {
            assert!(message.contains("without an ETag"), "{message}")
        }
        other => panic!("a missing ETag is an upload error, not {other:?}"),
    }
}

#[tokio::test]
async fn a_version_that_is_not_waiting_is_an_error() {
    let server = Server::start();
    server.ok("POST /file", created().to_string()).ok(
        "POST /file/file_1",
        file(vec![version(1, "error", "waiting", "simple")]).to_string(),
    );

    let data = b"the bundle bytes".to_vec();
    let upload = Upload::new("Avatar - x", "application/x-avatar");
    let mut source = || chunks(&data, 4);
    let error = server
        .client()
        .upload_file(&upload, &mut source)
        .await
        .expect_err("there is nothing to fill");
    match &error {
        UploadError::Upload(message) => assert!(message.contains("not waiting"), "{message}"),
        other => panic!("a version that is not waiting is an upload error, not {other:?}"),
    }
    assert_eq!(
        server.paths(),
        ["POST /file", "POST /file/file_1"],
        "no PUT goes out"
    );
}

#[tokio::test]
async fn upload_path_streams_the_file() {
    let server = Server::start();
    content_routes(&server, "simple", "waiting");
    let server_url = server.base_url();
    server
        .ok(
            "PUT /file/file_1/1/file/start",
            json!({ "url": format!("{server_url}/storage/content") }).to_string(),
        )
        .ok("PUT /storage/content", "")
        .ok("PUT /file/file_1/1/file/finish", "{}");
    finished(&server);

    let content = "the bundle bytes, larger than one chunk of a test".repeat(64);
    let path =
        std::env::temp_dir().join(format!("vrchat-toolkit-upload-{}.vrca", std::process::id()));
    std::fs::write(&path, &content).expect("the file is written");

    let upload = Upload::new("Avatar - x", "application/x-avatar").with_extension(".vrca");
    let file = server
        .client()
        .upload_path(&path, &upload)
        .await
        .expect("the upload goes through");
    let _ = std::fs::remove_file(&path);

    assert_eq!(file.id, "file_1");
    let put = server.hit("PUT /storage/content");
    assert_eq!(
        put.body,
        content.as_bytes(),
        "the bytes of the file, unread by the caller"
    );
    assert_eq!(
        put.header("content-md5"),
        Some(md5(content.as_bytes()).as_str())
    );
    assert_eq!(
        server.hit("POST /file/file_1").json()["fileSizeInBytes"],
        json!(content.len())
    );
}

#[tokio::test]
async fn a_file_that_cannot_be_opened_is_a_stream_error() {
    let server = Server::start();
    server.ok("POST /file", created().to_string());

    let upload = Upload::new("Avatar - x", "application/x-avatar");
    let error = server
        .client()
        .upload_path("/nonexistent/avatar.vrca", &upload)
        .await
        .expect_err("there is no such file");
    match &error {
        // The OS wording differs by platform ("No such file or directory" on Linux and macOS,
        // "The system cannot find the path specified" on Windows); the errno tail does not.
        UploadError::Stream(message) => assert!(message.contains("os error"), "{message}"),
        other => panic!("an unreadable file is a stream error, not {other:?}"),
    }
}

//! The typed endpoints against a fake API on the loopback interface: the paths and bodies they
//! send, the fields they keep of the answer, and the error a 401 comes back as.
//!
//! Every test talks to a `TcpListener` of its own on `127.0.0.1`; nothing goes out to the
//! network.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vrchat_toolkit_api::{
    AvatarPatch, AvatarQuery, CurrentUser, Error, FileUploadStart, NewAvatar, NewFile,
    NewFileVersion, ReleaseStatus, VrchatApi,
};

/// One scripted answer: `"METHOD /path?query"` and what to answer with.
#[derive(Debug, Clone)]
struct Route {
    request: String,
    status: u16,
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

    fn route(&self, request: &str, status: u16, body: impl Into<String>) -> &Self {
        self.routes.lock().unwrap().push(Route {
            request: request.to_string(),
            status,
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

    /// The one request that arrived.
    fn only_hit(&self) -> Hit {
        let hits = self.hits();
        assert_eq!(hits.len(), 1, "one request: {hits:?}");
        hits[0].clone()
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        401 => "Unauthorized",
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
    let (status, body) = match route {
        Some(route) => (route.status, route.body),
        None => (404, String::from("{\"error\":\"no such route\"}")),
    };
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        reason(status),
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body.as_bytes());
    stream.write_all(&out)?;
    stream.flush()
}

const ME: &str = r#"{
    "id": "usr_1",
    "displayName": "ぶらうん",
    "username": "brown",
    "currentAvatar": "avtr_1",
    "currentAvatarImageUrl": "https://files/avtr_1.png",
    "currentAvatarThumbnailImageUrl": "https://files/avtr_1-thumb.png",
    "currentAvatarTags": ["author_tag_all"],
    "bio": "hi",
    "status": "active",
    "statusDescription": "",
    "tags": ["system_trust_known"],
    "somethingNew": {"nested": true}
}"#;

#[tokio::test]
async fn current_user_decodes_the_fields_an_upload_reads() {
    let server = Server::start();
    server.ok("GET /auth/user", ME);

    let me: CurrentUser = server
        .client()
        .current_user()
        .await
        .expect("the login holds");

    assert_eq!(me.id, "usr_1");
    assert_eq!(me.display_name, "ぶらうん");
    assert_eq!(me.username.as_deref(), Some("brown"));
    assert_eq!(me.current_avatar.as_deref(), Some("avtr_1"));
    assert_eq!(
        me.current_avatar_image_url.as_deref(),
        Some("https://files/avtr_1.png")
    );
    assert_eq!(
        me.current_avatar_thumbnail_image_url.as_deref(),
        Some("https://files/avtr_1-thumb.png")
    );
    assert_eq!(me.current_avatar_tags, ["author_tag_all"]);
    assert_eq!(me.requires_two_factor_auth, None, "the login is through");
    assert_eq!(server.only_hit().path, "/auth/user");
}

#[tokio::test]
async fn verify_totp_sends_the_code_and_reads_verified() {
    let server = Server::start();
    server.ok(
        "POST /auth/twofactorauth/totp/verify",
        r#"{"verified": true}"#,
    );

    let answer = server
        .client()
        .verify_totp("123456")
        .await
        .expect("the code was sent");

    assert!(answer.verified);
    let hit = server.only_hit();
    assert_eq!(hit.method, "POST");
    assert_eq!(hit.json(), json!({ "code": "123456" }));
    assert_eq!(hit.header("content-type"), Some("application/json"));
}

#[tokio::test]
async fn verify_email_otp_posts_to_the_email_endpoint() {
    let server = Server::start();
    server.ok(
        "POST /auth/twofactorauth/emailotp/verify",
        r#"{"verified": false}"#,
    );

    let answer = server
        .client()
        .verify_email_otp("654321")
        .await
        .expect("the code was sent");

    assert!(!answer.verified, "a refused code is a 200 with false");
    assert_eq!(server.only_hit().json(), json!({ "code": "654321" }));
}

#[tokio::test]
async fn the_avatar_listing_is_one_page_of_the_users_own() {
    let server = Server::start();
    let path = "/avatars?user=me&n=100&offset=100&releaseStatus=all&sort=created&order=descending";
    server.ok(
        &format!("GET {path}"),
        r#"[
            {"id":"avtr_1","name":"a","description":"","authorId":"usr_1","authorName":"b",
             "tags":["author_tag_all"],"releaseStatus":"private","version":3,
             "imageUrl":"https://files/a.png","thumbnailImageUrl":"https://files/a-thumb.png",
             "unityPackages":[{"platform":"standalonewindows","unityVersion":"2022.3.22f1",
                               "assetVersion":1,"createdAt":"2026-01-01T00:00:00Z"}],
             "created_at":"2025-12-31T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"},
            {"id":"avtr_2","name":"b","releaseStatus":"public","version":0}
        ]"#,
    );

    let page = server
        .client()
        .avatars(&AvatarQuery::mine().limit(100).offset(100))
        .await
        .expect("the page is one array");

    assert_eq!(page.len(), 2);
    assert_eq!(page[0].id, "avtr_1");
    assert_eq!(page[0].release_status, ReleaseStatus::Private);
    assert_eq!(page[0].version, 3);
    assert_eq!(page[0].unity_packages[0].platform, "standalonewindows");
    assert_eq!(
        page[0].unity_packages[0].created_at.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
    assert_eq!(page[1].release_status, ReleaseStatus::Public);
    assert!(page[1].unity_packages.is_empty(), "a field may be missing");
    assert_eq!(server.only_hit().path, path);
}

#[tokio::test]
async fn create_avatar_sends_only_what_the_new_avatar_holds() {
    let server = Server::start();
    server.ok(
        "POST /avatars",
        r#"{"id":"avtr_9","name":"Avatar - a","releaseStatus":"private","version":0}"#,
    );

    let new = NewAvatar {
        description: Some("d".to_string()),
        tags: vec!["author_tag_all".to_string()],
        platform: Some("standalonewindows".to_string()),
        unity_version: Some("2022.3.22f1".to_string()),
        asset_version: Some(1),
        ..NewAvatar::new("Avatar - a")
    };
    let created = server
        .client()
        .create_avatar(&new)
        .await
        .expect("the avatar was reserved");

    assert_eq!(created.id, "avtr_9");
    let hit = server.only_hit();
    assert_eq!(hit.method, "POST");
    assert_eq!(
        hit.json(),
        json!({
            "name": "Avatar - a",
            "description": "d",
            "tags": ["author_tag_all"],
            "releaseStatus": "private",
            "platform": "standalonewindows",
            "unityVersion": "2022.3.22f1",
            "assetVersion": 1,
        }),
        "`unityPackageUrl` and `imageUrl` are left out when they are not set"
    );
}

#[tokio::test]
async fn update_avatar_puts_the_patch() {
    let server = Server::start();
    server.ok(
        "PUT /avatars/avtr_1",
        r#"{"id":"avtr_1","name":"a","version":4,"unityPackageUrl":"https://files/x.vrca"}"#,
    );

    let patch = AvatarPatch {
        asset_url: Some("https://files/x.vrca".to_string()),
        platform: Some("android".to_string()),
        unity_version: Some("2022.3.22f1".to_string()),
        asset_version: Some(1),
        ..AvatarPatch::default()
    };
    let updated = server
        .client()
        .update_avatar("avtr_1", &patch)
        .await
        .expect("the avatar was updated");

    assert_eq!(updated.version, 4, "the answer's version is one more");
    assert_eq!(
        server.only_hit().json(),
        json!({
            "assetUrl": "https://files/x.vrca",
            "platform": "android",
            "unityVersion": "2022.3.22f1",
            "assetVersion": 1,
        })
    );
}

#[tokio::test]
async fn a_created_file_is_the_record_with_its_versions() {
    let server = Server::start();
    server.ok(
        "POST /file",
        r#"{"id":"file_1","name":"Avatar - a","mimeType":"application/x-avatar",
            "extension":".vrca","tags":[],
            "versions":[{"version":0,"status":"waiting","createdAt":"2026-01-01T00:00:00Z",
                         "file":{"status":"waiting","category":"simple","sizeInBytes":10},
                         "signature":{"status":"waiting","category":"simple"}}]}"#,
    );

    let file = server
        .client()
        .create_file(&NewFile {
            extension: Some(".vrca".to_string()),
            ..NewFile::new("Avatar - a", "application/x-avatar")
        })
        .await
        .expect("the file was made");

    assert_eq!(file.id, "file_1");
    assert_eq!(file.mime_type, "application/x-avatar");
    let version = file.latest().expect("a version");
    assert_eq!(version.status, vrchat_toolkit_api::FileStatus::Waiting);
    assert_eq!(version.file.category.as_deref(), Some("simple"));
    assert_eq!(
        server.only_hit().json(),
        json!({
            "name": "Avatar - a",
            "mimeType": "application/x-avatar",
            "extension": ".vrca",
        })
    );
}

#[tokio::test]
async fn create_file_version_posts_the_hashes() {
    let server = Server::start();
    server.ok(
        "POST /file/file_1",
        r#"{"id":"file_1","versions":[{"version":0},{"version":1,"status":"waiting"}]}"#,
    );

    let version = NewFileVersion {
        signature_md5: "c2ln".to_string(),
        signature_size_in_bytes: 4,
        file_md5: "ZmlsZQ==".to_string(),
        file_size_in_bytes: 4,
    };
    let file = server
        .client()
        .create_file_version("file_1", &version)
        .await
        .expect("the version was made");

    assert_eq!(file.latest().unwrap().version, 1);
    assert_eq!(
        server.only_hit().json(),
        json!({
            "signatureMd5": "c2ln",
            "signatureSizeInBytes": 4,
            "fileMd5": "ZmlsZQ==",
            "fileSizeInBytes": 4,
        })
    );
}

#[tokio::test]
async fn file_start_and_finish_speak_for_one_part_or_all_of_it() {
    let server = Server::start();
    server.ok(
        "PUT /file/file_1/1/file/start",
        r#"{"url":"https://storage/one"}"#,
    );
    server.ok(
        "PUT /file/file_1/1/file/start?partNumber=2",
        r#"{"url":"https://storage/two"}"#,
    );
    server.ok("PUT /file/file_1/1/file/finish", "{}");
    server.ok(
        "PUT /file/file_1/1/signature/start",
        r#"{"url":"https://storage/sig"}"#,
    );
    server.ok("PUT /file/file_1/1/signature/finish", "{}");
    let client = server.client();

    let whole: FileUploadStart = client
        .start_file_version("file_1", 1)
        .await
        .expect("a URL for the whole content");
    assert_eq!(whole.url.as_deref(), Some("https://storage/one"));

    let part = client
        .start_file_version_part("file_1", 1, 2)
        .await
        .expect("a URL for one part");
    assert_eq!(part.url.as_deref(), Some("https://storage/two"));

    let etags = vec!["etag-a".to_string(), "etag-b".to_string()];
    client
        .finish_file_version("file_1", 1, &etags)
        .await
        .expect("the parts are put together");

    let signature = client
        .start_signature_version("file_1", 1)
        .await
        .expect("a URL for the signature");
    assert_eq!(signature.url.as_deref(), Some("https://storage/sig"));
    client
        .finish_signature_version("file_1", 1, &[])
        .await
        .expect("one PUT of the whole signature has no ETags to send");

    let hits = server.hits();
    assert_eq!(hits.len(), 5);
    assert_eq!(
        hits[2].json(),
        json!({ "etags": ["etag-a", "etag-b"] }),
        "the parts' ETags go in the finish"
    );
    assert!(
        hits[4].body.is_empty(),
        "an empty ETag list sends no body at all: {:?}",
        String::from_utf8_lossy(&hits[4].body)
    );
}

#[tokio::test]
async fn the_file_record_gives_the_url_of_its_newest_version() {
    let server = Server::start();
    server.ok(
        "GET /file/file_1",
        r#"{"id":"file_1","versions":[
            {"version":0,"status":"complete"},
            {"version":1,"status":"complete",
             "file":{"status":"complete","category":"multipart","sizeInBytes":9,
                     "url":"https://files/x.vrca",
                     "signature":{"fileSizeInBytes":9,"fileMd5":"bWQ1","fileSha256":"c2hh"}}}
        ]}"#,
    );

    let file = server
        .client()
        .file("file_1")
        .await
        .expect("the record was read");

    let latest = file.latest().expect("the newest version");
    assert_eq!(latest.version, 1);
    assert_eq!(latest.status, vrchat_toolkit_api::FileStatus::Complete);
    assert_eq!(latest.file.url.as_deref(), Some("https://files/x.vrca"));
    assert_eq!(
        latest
            .file
            .signature
            .as_ref()
            .and_then(|s| s.file_sha256.as_deref()),
        Some("c2hh")
    );
}

#[tokio::test]
async fn the_download_url_is_handed_out_without_a_request() {
    let server = Server::start();

    let url = server
        .client()
        .file_download_url("file_1", 1)
        .expect("a URL");

    assert_eq!(url, format!("{}/file/file_1/1/file", server.base_url()));
    assert!(
        server.hits().is_empty(),
        "the client does not follow redirects, so nothing is sent"
    );
}

#[tokio::test]
async fn deleting_sends_a_delete_and_takes_the_empty_answer() {
    let server = Server::start();
    server.ok("DELETE /avatars/avtr_1", "{}");
    server.ok("DELETE /file/file_1", "{}");
    let client = server.client();

    client
        .delete_avatar("avtr_1")
        .await
        .expect("the avatar is gone");
    client
        .delete_file("file_1")
        .await
        .expect("the file is gone");

    let hits = server.hits();
    assert_eq!(hits[0].method, "DELETE");
    assert_eq!(hits[0].path, "/avatars/avtr_1");
    assert_eq!(hits[1].method, "DELETE");
    assert_eq!(hits[1].path, "/file/file_1");
}

#[tokio::test]
async fn an_id_that_is_not_one_path_segment_is_refused_before_any_request() {
    let server = Server::start();
    let client = server.client();
    let bad = "../../auth/user";

    let errors = [
        client
            .avatar(bad)
            .await
            .expect_err("a traversal is not an id"),
        client
            .update_avatar(bad, &AvatarPatch::default())
            .await
            .expect_err("a traversal is not an id"),
        client
            .delete_avatar(bad)
            .await
            .expect_err("a traversal is not an id"),
        client
            .file(bad)
            .await
            .expect_err("a traversal is not an id"),
        client
            .start_file_version(bad, 1)
            .await
            .expect_err("a traversal is not an id"),
        client
            .finish_signature_version(bad, 1, &[])
            .await
            .expect_err("a traversal is not an id"),
        client
            .delete_file(bad)
            .await
            .expect_err("a traversal is not an id"),
    ];
    for error in errors {
        assert!(
            matches!(error, Error::Url(_)),
            "a bad id is a URL error: {error:?}"
        );
    }
    assert!(matches!(
        client.file_download_url(bad, 1),
        Err(Error::Url(_))
    ));
    for bad in ["file_1?x=1", "file_1#x", "file%2f1", "..", ""] {
        assert!(
            matches!(client.file(bad).await, Err(Error::Url(_))),
            "{bad:?}"
        );
    }
    assert!(
        server.hits().is_empty(),
        "nothing with such an id reaches the server"
    );
}

#[tokio::test]
async fn a_401_keeps_the_status_and_the_body() {
    let server = Server::start();
    let body = r#"{"error":{"message":"auth cookie is invalid","status_code":401}}"#;
    server.route("GET /auth/user", 401, body);

    let error = server
        .client()
        .current_user()
        .await
        .expect_err("a dead cookie is an error");

    let api = match &error {
        Error::Unauthorized(api) | Error::Api(api) => api,
        other => panic!("a 401 is an API error, not {other:?}"),
    };
    assert_eq!(api.status, 401);
    assert_eq!(
        api.text(),
        body,
        "the body the API answered with is kept as it came"
    );
}

#[tokio::test]
async fn a_404_is_an_error_with_its_status_and_body() {
    let server = Server::start();

    let error = server
        .client()
        .avatar("avtr_unknown")
        .await
        .expect_err("there is no such avatar");

    assert_eq!(error.status(), Some(404));
    match &error {
        Error::Api(api) => assert!(api.text().contains("no such route")),
        other => panic!("a 404 is an API error, not {other:?}"),
    }
}

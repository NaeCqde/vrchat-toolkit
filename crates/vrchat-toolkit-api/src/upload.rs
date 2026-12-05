//! One call that puts a file onto VRChat's storage: the record, the version, the content and
//! its signature.
//!
//! VRChat wants the hashes before the bytes. `POST /file` makes the record, `POST /file/{id}`
//! makes a version and is told the MD5 and the size of the content that will arrive, and only
//! then may the content be PUT to the URL that the `start` endpoint hands out (one PUT of
//! everything, or parts of it, each followed by its ETag). So the content is read twice: once
//! to hash it, once to send it. That is why the caller's bytes are a closure ([`Source`]) and
//! not a stream — nothing of the file is held between the two passes.
//!
//! ```
//! use vrchat_toolkit_api::{Upload, VrchatApi};
//!
//! # async fn run(client: &vrchat_toolkit_api::Client) -> Result<(), vrchat_toolkit_api::UploadError> {
//! let upload = Upload::new("Avatar - x", "application/x-avatar").with_extension(".vrca");
//! let file = client.upload_path("/tmp/avatar.vrca", &upload).await?;
//! println!("{} {}", file.id, file.name);
//! # Ok(())
//! # }
//! ```
//!
//! A caller whose bytes are not a file (a bundle made in memory, a download) passes its own
//! [`Source`] to [`VrchatApi::upload_file`] and keeps the streaming: the closure is called once
//! for each pass and has to start over from the first byte.

use std::fmt;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_core::Stream;
use md5::{Digest as _, Md5};

use crate::types::{File, FileStatus, FileUploadStart, NewFile, NewFileVersion};
use crate::{Client, Response, VrchatApi};
use reqwest_toolkit::Error;

/// How many bytes [`FileStream`] asks for at a time.
const CHUNK: usize = 64 * 1024;

/// Where the bytes of one upload come from: called once to hash the content (the MD5 has to be
/// known before the version is created), and once more to send it.
///
/// Each call has to give a stream over the *same* bytes from their start: the closure is the
/// caller's way of saying "read it again". The second pass is hashed as it goes and compared
/// with the first, so content that changed in between is [`UploadError::Stream`] instead of
/// being finished as the hashed content. Nothing is kept between the two passes, so one part
/// (`part_size`) is the most that is held at any moment — or the whole content when
/// [`Upload::part_size`] is 0, because one PUT of everything needs the length and the MD5 of
/// everything up front.
///
/// ```
/// use bytes::Bytes;
/// use std::pin::Pin;
/// use std::task::{Context, Poll};
///
/// /// The chunks of one slice, as a stream of `Bytes`.
/// struct Chunks(std::vec::IntoIter<Bytes>);
///
/// impl futures_core::Stream for Chunks {
///     type Item = Result<Bytes, std::convert::Infallible>;
///
///     fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
///         Poll::Ready(self.0.next().map(Ok))
///     }
/// }
///
/// # async fn run(client: &vrchat_toolkit_api::Client) -> Result<(), vrchat_toolkit_api::UploadError> {
/// use vrchat_toolkit_api::{Upload, VrchatApi};
///
/// let bytes = Bytes::from_static(b"the bundle");
/// let mut source = || {
///     let chunks: Vec<Bytes> = bytes.chunks(4).map(Bytes::copy_from_slice).collect();
///     Chunks(chunks.into_iter())
/// };
///
/// let upload = Upload::new("Avatar - x", "application/x-avatar").with_part_size(0);
/// let file = client.upload_file(&upload, &mut source).await?;
/// # let _ = file;
/// # Ok(())
/// # }
/// ```
pub type Source<'a, S> = &'a mut dyn FnMut() -> S;

/// What to upload, without the bytes: the record's name and type, the signature, and how the
/// content is cut up.
///
/// [`Upload::part_size`] is 0 by default, which is one PUT of the whole content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Upload {
    /// The name the file is listed under (`.vrca` is not part of it).
    pub name: String,
    /// The extension of the content (`.vrca`), when the API should know it before the first
    /// version.
    pub extension: Option<String>,
    /// The MIME type of the content (`application/x-avatar`, `image/png`, ...).
    pub mime_type: String,
    /// The librsync signature of the content, when the caller has one. It is computed by the
    /// caller (VRChat's own format), uploaded only when the API asks for it, and hashed here.
    pub signature: Option<Vec<u8>>,
    /// How many bytes one PUT carries: 0 for one PUT of everything, otherwise parts of this
    /// many bytes (the last one short).
    pub part_size: usize,
}

impl Upload {
    /// A file with this name and MIME type, one PUT of the whole content, no signature.
    #[must_use]
    pub fn new(name: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mime_type: mime_type.into(),
            ..Self::default()
        }
    }

    /// The content's extension, which the record carries (`.vrca`).
    #[must_use]
    pub fn with_extension(mut self, extension: impl Into<String>) -> Self {
        self.extension = Some(extension.into());
        self
    }

    /// The content's signature, computed by the caller.
    #[must_use]
    pub fn with_signature(mut self, signature: impl Into<Vec<u8>>) -> Self {
        self.signature = Some(signature.into());
        self
    }

    /// How many bytes one PUT carries (0, the default, is one PUT of everything).
    #[must_use]
    pub fn with_part_size(mut self, part_size: usize) -> Self {
        self.part_size = part_size;
        self
    }
}

/// Why an upload stopped before the file was complete.
#[derive(Debug)]
pub enum UploadError {
    /// The API, or the storage it pointed at, answered with a status the client does not
    /// accept (`Error::Api` / `Error::Unauthorized`), or did not answer at all
    /// (`Error::Transport`), or a path could not be made (`Error::Url`).
    Client(Error),
    /// The source gave an error instead of bytes, or the file could not be read.
    Stream(String),
    /// The bytes arrived, but the API's answer does not fit them: no upload URL, no ETag, no
    /// version, a version that is not waiting, or a source that ended before any byte.
    Upload(String),
}

impl fmt::Display for UploadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(error) => write!(f, "{error}"),
            Self::Stream(message) => write!(f, "the content could not be read: {message}"),
            Self::Upload(message) => write!(f, "the upload stopped: {message}"),
        }
    }
}

impl std::error::Error for UploadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Client(error) => Some(error),
            Self::Stream(_) | Self::Upload(_) => None,
        }
    }
}

impl From<Error> for UploadError {
    fn from(error: Error) -> Self {
        Self::Client(error)
    }
}

/// Which of the two things a version has: the content, or its signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Signature,
}

impl Kind {
    /// The word the endpoint's path uses (`file` / `signature`).
    fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Signature => "signature",
        }
    }
}

/// The body of [`VrchatApi::upload_file`], which delegates here (one `impl VrchatApi for Client`
/// is all a crate may have).
pub(crate) async fn upload<S, E>(
    client: &Client,
    upload: &Upload,
    source: Source<'_, S>,
) -> Result<File, UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: fmt::Display,
{
    let file = client
        .create_file(&NewFile {
            name: upload.name.clone(),
            mime_type: upload.mime_type.clone(),
            extension: upload.extension.clone(),
            tag: None,
        })
        .await?;

    // The hashes have to be known before the version exists, so the first pass reads the
    // content and keeps nothing of it.
    let (content_md5, content_size) = hash(source()).await?;
    let signature = upload.signature.as_deref().unwrap_or_default();
    let version = NewFileVersion {
        signature_md5: base64(&md5(signature)),
        signature_size_in_bytes: to_i64(signature.len())?,
        file_md5: base64(&content_md5),
        file_size_in_bytes: content_size,
    };
    let file = client.create_file_version(&file.id, &version).await?;

    let version = file.latest().ok_or_else(|| {
        UploadError::Upload(format!("the API answered file {} with no version", file.id))
    })?;
    let number = u32::try_from(version.version).map_err(|_| {
        UploadError::Upload(format!(
            "file {} has version {}, which is not a version number",
            file.id, version.version
        ))
    })?;
    let content = version.file.clone();
    let signature_status = version.signature.status;

    if content.status != FileStatus::Waiting {
        return Err(UploadError::Upload(format!(
            "the content of file {} version {number} is {}, not waiting for it",
            file.id,
            status(content.status)
        )));
    }

    send_stream(
        client,
        &file.id,
        number,
        Kind::File,
        &upload.mime_type,
        upload.part_size,
        is_simple(&content.category, upload.part_size),
        source(),
        content_md5,
        content_size,
    )
    .await?;

    // The signature is small enough to hold, and the API only wants it when the version
    // asks for one.
    if signature_status == FileStatus::Waiting {
        if let Some(signature) = upload.signature.as_deref() {
            send_bytes(
                client,
                &file.id,
                number,
                Kind::Signature,
                &upload.mime_type,
                upload.part_size,
                is_simple(&version.signature.category, upload.part_size),
                signature,
            )
            .await?;
        }
    }

    Ok(client.file(&file.id).await?)
}

/// The body of [`VrchatApi::upload_path`]: the file itself as the source.
pub(crate) async fn upload_path(
    client: &Client,
    path: impl AsRef<Path> + Send,
    upload: &Upload,
) -> Result<File, UploadError> {
    // The open is the `std` call (`tokio::fs` runs the reads themselves on the blocking
    // pool), so the closure can build a fresh stream without an executor.
    let path = path.as_ref().to_path_buf();
    let mut source = || FileStream::open(&path);
    self::upload(client, upload, &mut source).await
}

/// The MD5 of everything `stream` gives, and how many bytes that was.
async fn hash<S, E>(mut stream: S) -> Result<([u8; 16], i64), UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: fmt::Display,
{
    let mut hasher = Md5::new();
    let mut size: i64 = 0;
    while let Some(item) = next(&mut stream).await {
        let bytes = item.map_err(|error| UploadError::Stream(format!("{error}")))?;
        hasher.update(&bytes);
        size = size
            .checked_add(to_i64(bytes.len())?)
            .ok_or_else(|| UploadError::Upload("the content is longer than an i64".to_string()))?;
    }
    if size == 0 {
        return Err(UploadError::Upload(
            "the source gave no bytes at all (an empty file cannot be uploaded)".to_string(),
        ));
    }
    Ok((hasher.finalize().into(), size))
}

/// One PUT of everything, or parts of `part_size` with their ETags.
///
/// At most one part is held at a time, plus whatever one chunk of the stream brings. The bytes
/// are hashed as they go and compared with `expected_md5` / `expected_size` (the first pass),
/// so content that changed between the two passes is not finished as if it were the hashed
/// content.
#[allow(clippy::too_many_arguments)]
async fn send_stream<S, E>(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    mime: &str,
    part_size: usize,
    simple: bool,
    mut stream: S,
    expected_md5: [u8; 16],
    expected_size: i64,
) -> Result<(), UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: fmt::Display,
{
    if simple {
        let mut content = Vec::new();
        while let Some(item) = next(&mut stream).await {
            let bytes = item.map_err(|error| UploadError::Stream(format!("{error}")))?;
            content.extend_from_slice(&bytes);
        }
        if content.is_empty() {
            return Err(UploadError::Upload(
                "the source gave no bytes at all (an empty file cannot be uploaded)".to_string(),
            ));
        }
        same_content(
            &md5(&content),
            to_i64(content.len())?,
            &expected_md5,
            expected_size,
        )?;
        return put_whole(client, file_id, version, kind, mime, content, "the content").await;
    }

    // A part is at least one byte: `is_simple` already caught the 0 case.
    let part_size = part_size.max(1);
    let mut pending: Vec<u8> = Vec::new();
    let mut etags: Vec<String> = Vec::new();
    let mut part = 0u32;
    let mut hasher = Md5::new();
    let mut sent: i64 = 0;
    loop {
        let more = read_some(&mut stream, &mut pending, part_size).await?;
        if pending.is_empty() {
            if more {
                continue;
            }
            break;
        }
        part += 1;
        let bytes = if pending.len() > part_size {
            pending.drain(..part_size).collect()
        } else {
            std::mem::take(&mut pending)
        };
        hasher.update(&bytes);
        sent = sent
            .checked_add(to_i64(bytes.len())?)
            .ok_or_else(|| UploadError::Upload("the content is longer than an i64".to_string()))?;
        let etag = put_part(client, file_id, version, kind, mime, part, bytes).await?;
        etags.push(etag);
        if !more {
            break;
        }
    }
    if etags.is_empty() {
        return Err(UploadError::Upload(
            "the source gave no bytes at all (an empty file cannot be uploaded)".to_string(),
        ));
    }
    same_content(
        &hasher.finalize().into(),
        sent,
        &expected_md5,
        expected_size,
    )?;
    finish(client, file_id, version, kind, &etags).await
}

/// Refuses a second pass that is not the bytes the first pass hashed (and that the version was
/// made with): a file that changed in between is not uploaded as if it had not.
fn same_content(
    md5: &[u8; 16],
    size: i64,
    expected_md5: &[u8; 16],
    expected_size: i64,
) -> Result<(), UploadError> {
    if md5 != expected_md5 || size != expected_size {
        return Err(UploadError::Stream(format!(
            "the source gave other bytes on the second pass ({size} bytes instead of the {expected_size} that were hashed); each pass has to give the same content"
        )));
    }
    Ok(())
}

/// The same, for bytes that are already in memory (the signature).
#[allow(clippy::too_many_arguments)]
async fn send_bytes(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    mime: &str,
    part_size: usize,
    simple: bool,
    bytes: &[u8],
) -> Result<(), UploadError> {
    if bytes.is_empty() {
        return Err(UploadError::Upload(format!(
            "the signature is empty, so there is nothing to upload as its {}",
            kind.as_str()
        )));
    }
    if simple {
        return put_whole(
            client,
            file_id,
            version,
            kind,
            mime,
            bytes.to_vec(),
            "the signature",
        )
        .await;
    }

    let mut etags = Vec::new();
    for (index, part) in bytes.chunks(part_size.max(1)).enumerate() {
        let number = u32::try_from(index + 1)
            .map_err(|_| UploadError::Upload("the signature has too many parts".to_string()))?;
        let etag = put_part(client, file_id, version, kind, mime, number, part.to_vec()).await?;
        etags.push(etag);
    }
    finish(client, file_id, version, kind, &etags).await
}

/// `start`, one PUT of everything, `finish` with no ETags.
#[allow(clippy::too_many_arguments)]
async fn put_whole(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    mime: &str,
    bytes: Vec<u8>,
    label: &str,
) -> Result<(), UploadError> {
    let url = start(client, file_id, version, kind, None, label).await?;
    put(client, &url, mime, bytes).await?;
    finish(client, file_id, version, kind, &[]).await
}

/// `start?partNumber=`, the PUT of that part, and the ETag the storage answered with.
#[allow(clippy::too_many_arguments)]
async fn put_part(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    mime: &str,
    part: u32,
    bytes: Vec<u8>,
) -> Result<String, UploadError> {
    let label = format!("part {part}");
    let url = start(client, file_id, version, kind, Some(part), &label).await?;
    let answer = put(client, &url, mime, bytes).await?;
    answer
        .headers
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| {
            UploadError::Upload(format!(
                "the storage answered {label} of file {file_id} version {version} without an ETag"
            ))
        })
}

/// `PUT` to the URL the API handed out, with the MIME type and the MD5 of these bytes.
async fn put(
    client: &Client,
    url: &str,
    mime: &str,
    bytes: Vec<u8>,
) -> Result<Response, UploadError> {
    let answer = client
        .put(url)
        // The storage URL is signed for this one request: a second attempt is a different
        // upload as far as the server knows, so nothing here is retried.
        .once()
        .header("Content-Type", mime)
        .header("Content-MD5", base64(&md5(&bytes)))
        .body(bytes)
        .send()
        .await?;
    Ok(answer)
}

/// `PUT .../{kind}/start[?partNumber=]`: where those bytes go.
async fn start(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    part: Option<u32>,
    label: &str,
) -> Result<String, UploadError> {
    let started: FileUploadStart = match (kind, part) {
        (Kind::File, None) => client.start_file_version(file_id, version).await?,
        (Kind::File, Some(part)) => {
            client
                .start_file_version_part(file_id, version, part)
                .await?
        }
        (Kind::Signature, None) => client.start_signature_version(file_id, version).await?,
        (Kind::Signature, Some(part)) => {
            client
                .start_signature_version_part(file_id, version, part)
                .await?
        }
    };
    started.url.filter(|url| !url.is_empty()).ok_or_else(|| {
        UploadError::Upload(format!(
            "the API answered no URL for the {} of file {file_id} version {version} ({label})",
            kind.as_str()
        ))
    })
}

/// `PUT .../{kind}/finish`: no body when one PUT carried everything, the ETags when parts did.
async fn finish(
    client: &Client,
    file_id: &str,
    version: u32,
    kind: Kind,
    etags: &[String],
) -> Result<(), UploadError> {
    match kind {
        Kind::File => client.finish_file_version(file_id, version, etags).await?,
        Kind::Signature => {
            client
                .finish_signature_version(file_id, version, etags)
                .await?
        }
    }
    Ok(())
}

/// Reads from `stream` until `pending` holds `part_size` bytes or the stream ends; `true` when
/// the stream had more.
async fn read_some<S, E>(
    stream: &mut S,
    pending: &mut Vec<u8>,
    part_size: usize,
) -> Result<bool, UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: fmt::Display,
{
    while pending.len() < part_size {
        match next(stream).await {
            Some(Ok(bytes)) => {
                pending.extend_from_slice(&bytes);
                if pending.len() >= part_size {
                    return Ok(true);
                }
            }
            Some(Err(error)) => return Err(UploadError::Stream(format!("{error}"))),
            None => return Ok(false),
        }
    }
    Ok(true)
}

/// The next item of a stream, as a future.
async fn next<S, E>(stream: &mut S) -> Option<Result<Bytes, E>>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// `true` when the API wants the whole thing in one PUT: the caller asked for it
/// (`part_size == 0`), or the version says the storage takes it that way (`category: "simple"`).
fn is_simple(category: &Option<String>, part_size: usize) -> bool {
    part_size == 0 || category.as_deref() == Some("simple")
}

/// The content's status as the API spells it, for a message.
fn status(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Waiting => "waiting",
        FileStatus::Complete => "complete",
        FileStatus::Error => "error",
        FileStatus::Unknown => "a status this crate does not name",
    }
}

/// A length as the API's `i64`.
fn to_i64(len: usize) -> Result<i64, UploadError> {
    i64::try_from(len)
        .map_err(|_| UploadError::Upload("the content is longer than an i64".to_string()))
}

/// The base64 the API wants for an MD5.
fn base64(md5: &[u8; 16]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(md5)
}

/// The MD5 of `bytes`.
fn md5(bytes: &[u8]) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

/// The bytes of a file, a chunk at a time, for [`VrchatApi::upload_path`].
///
/// The open is a `std` call (a few microseconds of metadata); the reads go through
/// `tokio::fs`, which runs them on the blocking pool, so nothing blocks the caller's executor.
struct FileStream {
    file: Option<tokio::fs::File>,
    error: Option<std::io::Error>,
}

impl FileStream {
    /// The file at `path`, opened now; a failure to open it is the stream's first item.
    fn open(path: &Path) -> Self {
        match std::fs::File::open(path) {
            Ok(file) => Self {
                file: Some(tokio::fs::File::from_std(file)),
                error: None,
            },
            Err(error) => Self {
                file: None,
                error: Some(error),
            },
        }
    }
}

impl Stream for FileStream {
    type Item = std::io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        use tokio::io::{AsyncRead, ReadBuf};

        let this = self.get_mut();
        if let Some(error) = this.error.take() {
            return Poll::Ready(Some(Err(error)));
        }
        let Some(file) = this.file.as_mut() else {
            return Poll::Ready(None);
        };
        let mut bytes = vec![0u8; CHUNK];
        let mut buf = ReadBuf::new(&mut bytes);
        match Pin::new(file).poll_read(cx, &mut buf) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => {
                this.file = None;
                Poll::Ready(Some(Err(error)))
            }
            Poll::Ready(Ok(())) => {
                let filled = buf.filled().len();
                if filled == 0 {
                    this.file = None;
                    return Poll::Ready(None);
                }
                bytes.truncate(filled);
                Poll::Ready(Some(Ok(Bytes::from(bytes))))
            }
        }
    }
}

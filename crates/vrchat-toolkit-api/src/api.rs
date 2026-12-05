//! One method per endpoint an avatar upload uses, on the crate's [`Client`].
//!
//! The client itself comes from `reqwest-toolkit`, a foreign type, so the methods are an
//! extension trait: bring it in once and call them on any client.
//!
//! ```no_run
//! use vrchat_toolkit_api::{AvatarQuery, VrchatApi};
//!
//! # async fn run(client: &vrchat_toolkit_api::Client) -> Result<(), vrchat_toolkit_api::Error> {
//! let me = client.current_user().await?;
//! println!("{}", me.display_name);
//!
//! let mine = client.avatars(&AvatarQuery::mine().limit(100)).await?;
//! println!("{} avatars", mine.len());
//! # Ok(())
//! # }
//! ```
//!
//! Every method is the plain endpoint: the response type of [`crate::types`], the request body
//! of the same. A status that is not a 2xx is the client's own error, which carries the status
//! and the body (`Error::Api` / `Error::Unauthorized`), so nothing is lost on the way.

use crate::types::{
    Avatar, AvatarPatch, AvatarQuery, CurrentUser, File, FileUploadStart, NewAvatar, NewFile,
    NewFileVersion, TwoFactorVerify,
};
use crate::upload::{Source, Upload, UploadError};
use reqwest_toolkit::{Client, Error};

/// The endpoints of a VRChat avatar upload, as one method each.
///
/// Every id is put in the path as one segment: the ids the API hands out (`avtr_...`,
/// `file_...`) are letters, digits, `-` and `_`, and anything else (a `/`, `?`, `#`, `%` or a
/// `..`) is refused with [`Error::Url`] instead of being sent, so it cannot choose another
/// endpoint of the API (with the client's cookie).
// The futures are `Send` for every client that is (`Client` is), but the trait cannot say so
// without boxing them; the lint asks for that bound in the signature.
#[allow(async_fn_in_trait)]
pub trait VrchatApi {
    /// `GET /auth/user`: who the cookie belongs to, and whether the login still holds.
    ///
    /// This is also the login: the client sends its Cookie (or the `Basic` header a caller set
    /// for this one request), and the answer says whether a two-factor step is still needed
    /// (`requires_two_factor_auth`).
    ///
    /// # Errors
    ///
    /// The client's error: 401 when the cookie is dead (and no hook logged in again), 429 and
    /// 5xx as the client's waits decide.
    async fn current_user(&self) -> Result<CurrentUser, Error>;

    /// `POST /auth/twofactorauth/totp/verify`: the 6 digits of the authenticator app.
    ///
    /// # Errors
    ///
    /// The client's error; a code the API refuses is a 200 with `verified: false`.
    async fn verify_totp(&self, code: &str) -> Result<TwoFactorVerify, Error>;

    /// `POST /auth/twofactorauth/emailotp/verify`: the code VRChat mailed.
    ///
    /// # Errors
    ///
    /// The client's error; a code the API refuses is a 200 with `verified: false`.
    async fn verify_email_otp(&self, code: &str) -> Result<TwoFactorVerify, Error>;

    /// `GET /avatars`: one page of a listing (the whole answer, which is the page).
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn avatars(&self, query: &AvatarQuery) -> Result<Vec<Avatar>, Error>;

    /// `GET /avatars/{id}`: one avatar as it stands (its `release_status`, `version`,
    /// `unity_packages`).
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn avatar(&self, id: &str) -> Result<Avatar, Error>;

    /// `POST /avatars`: reserve an avatar, before its bundle exists.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn create_avatar(&self, avatar: &NewAvatar) -> Result<Avatar, Error>;

    /// `PUT /avatars/{id}`: change what the patch sets and nothing else.
    ///
    /// An upload sets the bundle and the image in one call (`asset_url`, `image_url`,
    /// `platform`, `unity_version`, `asset_version`), which is also what points the avatar at
    /// the newest upload: the answer's `version` is one more.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn update_avatar(&self, id: &str, patch: &AvatarPatch) -> Result<Avatar, Error>;

    /// `DELETE /avatars/{id}`: delete an avatar.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn delete_avatar(&self, id: &str) -> Result<(), Error>;

    /// `POST /file`: make a file record, before a version exists.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn create_file(&self, file: &NewFile) -> Result<File, Error>;

    /// `GET /file/{id}`: the file with every version; the newest one's `file.url` is what an
    /// avatar record refers to.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn file(&self, id: &str) -> Result<File, Error>;

    /// `POST /file/{id}`: the next version, with the hashes of the content that will arrive.
    ///
    /// The answer's newest version is the one to fill: its `file.status` is `waiting` until the
    /// content is there.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn create_file_version(
        &self,
        file_id: &str,
        version: &NewFileVersion,
    ) -> Result<File, Error>;

    /// `PUT /file/{file_id}/{version}/file/start`: where to PUT the whole content.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn start_file_version(
        &self,
        file_id: &str,
        version: u32,
    ) -> Result<FileUploadStart, Error>;

    /// `PUT /file/{file_id}/{version}/file/start?partNumber={part}`: where to PUT one part of
    /// the content.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn start_file_version_part(
        &self,
        file_id: &str,
        version: u32,
        part: u32,
    ) -> Result<FileUploadStart, Error>;

    /// `PUT /file/{file_id}/{version}/file/finish`: the content is there (the parts' ETags are
    /// what the API puts it together from; an empty list is what one PUT of everything sends).
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn finish_file_version(
        &self,
        file_id: &str,
        version: u32,
        etags: &[String],
    ) -> Result<(), Error>;

    /// `PUT /file/{file_id}/{version}/signature/start`: where to PUT the whole signature.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn start_signature_version(
        &self,
        file_id: &str,
        version: u32,
    ) -> Result<FileUploadStart, Error>;

    /// `PUT /file/{file_id}/{version}/signature/start?partNumber={part}`: where to PUT one part
    /// of the signature.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn start_signature_version_part(
        &self,
        file_id: &str,
        version: u32,
        part: u32,
    ) -> Result<FileUploadStart, Error>;

    /// `PUT /file/{file_id}/{version}/signature/finish`: the signature is there.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn finish_signature_version(
        &self,
        file_id: &str,
        version: u32,
        etags: &[String],
    ) -> Result<(), Error>;

    /// `GET /file/{file_id}/{version}/file`: the URL the content is served from.
    ///
    /// Nothing is sent: the client does not follow a redirect (a 3xx would be an error there),
    /// and this endpoint answers with one to the storage. A caller that wants the bytes asks for
    /// this URL with a client of its own.
    ///
    /// # Errors
    ///
    /// [`Error::Url`] when the path cannot be turned into a URL.
    fn file_download_url(&self, file_id: &str, version: u32) -> Result<String, Error>;

    /// `DELETE /file/{id}`: delete a file and every version of it.
    ///
    /// # Errors
    ///
    /// The client's error.
    async fn delete_file(&self, file_id: &str) -> Result<(), Error>;

    /// The whole upload in one call: `POST /file`, the version with the content's MD5 and
    /// size, the content itself, its signature when the API asks for one, and `GET /file/{id}`
    /// (which is answered with the finished file).
    ///
    /// The bytes come from `source`, which is called twice — once to hash the content (the
    /// MD5 has to be known before the version exists), once to send it — so each call has to
    /// give the same bytes from their start. Nothing of the content is kept between the two
    /// passes except, with [`Upload::part_size`] 0, the one PUT that carries all of it.
    ///
    /// The signature is uploaded only when the version the API answered is waiting for one
    /// (`signature.status`); VRChat's own signature format is computed by the caller, not
    /// here.
    ///
    /// # Errors
    ///
    /// [`UploadError::Client`] when the API or the storage answered with a status the client
    /// does not accept, [`UploadError::Stream`] when the source gave an error or a second pass
    /// that is not the bytes the first pass hashed (so the content changed in between), and
    /// [`UploadError::Upload`] when the answer does not fit the bytes: an empty source, no
    /// upload URL, no ETag on a part, or a version that is not waiting.
    async fn upload_file<S, E>(
        &self,
        upload: &Upload,
        source: Source<'_, S>,
    ) -> Result<File, UploadError>
    where
        S: futures_core::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
        E: std::fmt::Display;

    /// The same upload, with the bytes of the file at `path` as the source.
    ///
    /// The file is opened twice (once per pass) and read through `tokio::fs`, a chunk at a
    /// time, so nothing of it is held beyond the part being sent.
    ///
    /// # Errors
    ///
    /// The same as [`VrchatApi::upload_file`], with a file that cannot be read as
    /// [`UploadError::Stream`].
    async fn upload_path(
        &self,
        path: impl AsRef<std::path::Path> + Send,
        upload: &Upload,
    ) -> Result<File, UploadError>;
}

/// The body of a `finish` that puts parts together.
#[derive(serde::Serialize)]
struct Etags<'a> {
    etags: &'a [String],
}

impl VrchatApi for Client {
    async fn current_user(&self) -> Result<CurrentUser, Error> {
        self.get("/auth/user").send().await?.json()
    }

    async fn verify_totp(&self, code: &str) -> Result<TwoFactorVerify, Error> {
        self.post("/auth/twofactorauth/totp/verify")
            .json(&Code { code })
            .send()
            .await?
            .json()
    }

    async fn verify_email_otp(&self, code: &str) -> Result<TwoFactorVerify, Error> {
        self.post("/auth/twofactorauth/emailotp/verify")
            .json(&Code { code })
            .send()
            .await?
            .json()
    }

    async fn avatars(&self, query: &AvatarQuery) -> Result<Vec<Avatar>, Error> {
        let mut request = self.get("/avatars");
        for (name, value) in query.pairs() {
            request = request.query(name, value);
        }
        request.send().await?.json()
    }

    async fn avatar(&self, id: &str) -> Result<Avatar, Error> {
        let id = path_id(id)?;
        self.get(format!("/avatars/{id}")).send().await?.json()
    }

    async fn create_avatar(&self, avatar: &NewAvatar) -> Result<Avatar, Error> {
        self.post("/avatars").json(avatar).send().await?.json()
    }

    async fn update_avatar(&self, id: &str, patch: &AvatarPatch) -> Result<Avatar, Error> {
        let id = path_id(id)?;
        self.put(format!("/avatars/{id}"))
            .json(patch)
            .send()
            .await?
            .json()
    }

    async fn delete_avatar(&self, id: &str) -> Result<(), Error> {
        let id = path_id(id)?;
        self.delete(format!("/avatars/{id}")).send().await?;
        Ok(())
    }

    async fn create_file(&self, file: &NewFile) -> Result<File, Error> {
        self.post("/file").json(file).send().await?.json()
    }

    async fn file(&self, id: &str) -> Result<File, Error> {
        let id = path_id(id)?;
        self.get(format!("/file/{id}")).send().await?.json()
    }

    async fn create_file_version(
        &self,
        file_id: &str,
        version: &NewFileVersion,
    ) -> Result<File, Error> {
        let file_id = path_id(file_id)?;
        self.post(format!("/file/{file_id}"))
            .json(version)
            .send()
            .await?
            .json()
    }

    async fn start_file_version(
        &self,
        file_id: &str,
        version: u32,
    ) -> Result<FileUploadStart, Error> {
        start(self, "file", file_id, version, None).await
    }

    async fn start_file_version_part(
        &self,
        file_id: &str,
        version: u32,
        part: u32,
    ) -> Result<FileUploadStart, Error> {
        start(self, "file", file_id, version, Some(part)).await
    }

    async fn finish_file_version(
        &self,
        file_id: &str,
        version: u32,
        etags: &[String],
    ) -> Result<(), Error> {
        finish(self, "file", file_id, version, etags).await
    }

    async fn start_signature_version(
        &self,
        file_id: &str,
        version: u32,
    ) -> Result<FileUploadStart, Error> {
        start(self, "signature", file_id, version, None).await
    }

    async fn start_signature_version_part(
        &self,
        file_id: &str,
        version: u32,
        part: u32,
    ) -> Result<FileUploadStart, Error> {
        start(self, "signature", file_id, version, Some(part)).await
    }

    async fn finish_signature_version(
        &self,
        file_id: &str,
        version: u32,
        etags: &[String],
    ) -> Result<(), Error> {
        finish(self, "signature", file_id, version, etags).await
    }

    fn file_download_url(&self, file_id: &str, version: u32) -> Result<String, Error> {
        let file_id = path_id(file_id)?;
        self.url(&format!("/file/{file_id}/{version}/file"))
    }

    async fn delete_file(&self, file_id: &str) -> Result<(), Error> {
        let file_id = path_id(file_id)?;
        self.delete(format!("/file/{file_id}")).send().await?;
        Ok(())
    }

    async fn upload_file<S, E>(
        &self,
        upload: &Upload,
        source: Source<'_, S>,
    ) -> Result<File, UploadError>
    where
        S: futures_core::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        crate::upload::upload(self, upload, source).await
    }

    async fn upload_path(
        &self,
        path: impl AsRef<std::path::Path> + Send,
        upload: &Upload,
    ) -> Result<File, UploadError> {
        crate::upload::upload_path(self, path, upload).await
    }
}

/// The body of a two-factor verification.
#[derive(serde::Serialize)]
struct Code<'a> {
    code: &'a str,
}

/// The id as one path segment, or [`Error::Url`] when it is not one.
///
/// The ids the API hands out (`avtr_...`, `file_...`, `usr_...`) are ASCII letters, digits,
/// `-` and `_`. Anything else (a `/`, `?`, `#`, `%`, a `..`, an empty string) would change
/// which path the request reaches while the client's cookie goes with it, so it is refused
/// rather than escaped.
fn path_id(id: &str) -> Result<&str, Error> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::Url(format!(
            "an id has to be ASCII letters, digits, - and _ (not {id:?})"
        )));
    }
    Ok(id)
}

/// `PUT .../{kind}/start`, with `?partNumber=` when a part is wanted.
async fn start(
    client: &Client,
    kind: &str,
    file_id: &str,
    version: u32,
    part: Option<u32>,
) -> Result<FileUploadStart, Error> {
    let file_id = path_id(file_id)?;
    let mut request = client.put(format!("/file/{file_id}/{version}/{kind}/start"));
    if let Some(part) = part {
        request = request.query("partNumber", part.to_string());
    }
    request.send().await?.json()
}

/// `PUT .../{kind}/finish`: no body when there is nothing to put together (one PUT of the whole
/// content), the ETags of the parts otherwise.
async fn finish(
    client: &Client,
    kind: &str,
    file_id: &str,
    version: u32,
    etags: &[String],
) -> Result<(), Error> {
    let file_id = path_id(file_id)?;
    let path = format!("/file/{file_id}/{version}/{kind}/finish");
    let request = client.put(path);
    let request = if etags.is_empty() {
        request
    } else {
        request.json(&Etags { etags })
    };
    request.send().await?;
    Ok(())
}

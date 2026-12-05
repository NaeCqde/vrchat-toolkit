//! The JSON the typed endpoints ([`crate::api`]) take and hand back.
//!
//! Only what an avatar upload touches: the ids, the name, the description, the tags, the
//! release status, an avatar's image and bundle URLs, and a file and its versions. A field the
//! API adds later does not break a decode (nothing denies an unknown field), and a field that
//! may be missing is an `Option` or carries `#[serde(default)]`.

use serde::{Deserialize, Serialize};

/// The status of an avatar: `private`, `public` or `hidden`.
///
/// [`ReleaseStatus::All`] is not a status an avatar has: it is what a query asks for —
/// `?releaseStatus=all` lists the user's own avatars whatever their status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseStatus {
    /// Only the owner sees it.
    #[default]
    Private,
    /// Everyone sees it.
    Public,
    /// Only reachable by a direct link.
    Hidden,
    /// A query value: every status (never what an avatar answers).
    All,
}

impl ReleaseStatus {
    /// The value the API uses (the same spelling serde writes).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Public => "public",
            Self::Hidden => "hidden",
            Self::All => "all",
        }
    }
}

/// What a file version is doing: `waiting` for content, `complete`, or `error`.
///
/// Any other status VRChat answers is kept as [`FileStatus::Unknown`], so a decode survives a
/// status this crate does not name yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    /// The API waits for the content of this version.
    #[default]
    Waiting,
    /// The content is there and processed.
    Complete,
    /// The upload failed.
    Error,
    /// A status this crate does not name.
    #[serde(other)]
    Unknown,
}

/// How a listing sorts (the `sort` of [`AvatarQuery`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AvatarSort {
    /// The newest first (with [`Order::Descending`]), which is the order a list of one's own
    /// avatars wants.
    #[default]
    Created,
    /// The last change first.
    Updated,
}

impl AvatarSort {
    /// The value the API uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
        }
    }
}

/// The direction of a listing's sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    /// Oldest first.
    Ascending,
    /// Newest first.
    #[default]
    Descending,
}

impl Order {
    /// The value the API uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }
}

/// `GET /auth/user`: who the cookie belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentUser {
    /// `usr_...`.
    #[serde(default)]
    pub id: String,
    /// The name shown in the client.
    #[serde(default)]
    pub display_name: String,
    /// The name used to log in.
    #[serde(default)]
    pub username: Option<String>,
    /// The avatar the account wears (`avtr_...`).
    #[serde(default)]
    pub current_avatar: Option<String>,
    /// The full image of [`CurrentUser::current_avatar`].
    #[serde(default)]
    pub current_avatar_image_url: Option<String>,
    /// The thumbnail of [`CurrentUser::current_avatar`].
    #[serde(default)]
    pub current_avatar_thumbnail_image_url: Option<String>,
    /// The tags of [`CurrentUser::current_avatar`].
    #[serde(default)]
    pub current_avatar_tags: Vec<String>,
    /// The profile text.
    #[serde(default)]
    pub bio: Option<String>,
    /// `active`, `ask me`, `busy`, `offline` or `join me`.
    #[serde(default)]
    pub status: Option<String>,
    /// The text next to [`CurrentUser::status`].
    #[serde(default)]
    pub status_description: Option<String>,
    /// The account's tags (a `system_...` one says what the account may do).
    #[serde(default)]
    pub tags: Vec<String>,
    /// The two-factor methods the account wants before the login counts (`totp`,
    /// `emailOtp`, `otp`). Absent once the login is through.
    #[serde(default)]
    pub requires_two_factor_auth: Option<Vec<String>>,
}

/// `POST /auth/twofactorauth/{totp,emailotp}/verify`: whether the code was accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoFactorVerify {
    /// `true` once the code was right.
    #[serde(default)]
    pub verified: bool,
    /// The method the code was for, when the API names one.
    #[serde(default)]
    pub method: Option<String>,
}

/// One bundle of an avatar, as `unityPackages` holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityPackage {
    /// `standalonewindows`, `android`, `ios`, ...
    #[serde(default)]
    pub platform: String,
    /// The Unity version the bundle was made with.
    #[serde(default)]
    pub unity_version: Option<String>,
    /// The asset version of the bundle (an upload of a replacement is one more).
    #[serde(default)]
    pub asset_version: Option<i64>,
    /// When the bundle was uploaded.
    #[serde(default)]
    pub created_at: Option<String>,
}

/// An avatar: `GET /avatars`, `GET /avatars/{id}`, the answer to `POST` and `PUT /avatars`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Avatar {
    /// `avtr_...`.
    #[serde(default)]
    pub id: String,
    /// The name the avatar is listed under.
    #[serde(default)]
    pub name: String,
    /// The description.
    #[serde(default)]
    pub description: Option<String>,
    /// The `usr_...` of the author.
    #[serde(default)]
    pub author_id: String,
    /// The name of the author.
    #[serde(default)]
    pub author_name: String,
    /// The tags (`author_tag_...` says which worlds show it).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Private, public or hidden.
    #[serde(default)]
    pub release_status: ReleaseStatus,
    /// How many times the avatar was updated.
    #[serde(default)]
    pub version: i64,
    /// The full image.
    #[serde(default)]
    pub image_url: String,
    /// The square thumbnail.
    #[serde(default)]
    pub thumbnail_image_url: String,
    /// The newest bundle's URL, as the API gives it.
    #[serde(default)]
    pub unity_package_url: Option<String>,
    /// When [`Avatar::unity_package_url`] last changed.
    #[serde(default)]
    pub unity_package_updated_at: Option<String>,
    /// One entry per platform that has a bundle.
    #[serde(default)]
    pub unity_packages: Vec<UnityPackage>,
    /// When the avatar was made.
    #[serde(default)]
    pub created_at: String,
    /// When it last changed.
    #[serde(default)]
    pub updated_at: String,
}

/// One upload part of a file version that is still assembling
/// ([`FileVersionUploadStatus`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadPart {
    /// The part's number, from 1.
    #[serde(default)]
    pub part_number: i64,
    /// The ETag the storage answered the part with.
    #[serde(default)]
    pub etag: Option<String>,
    /// How many bytes the part holds.
    #[serde(default)]
    pub size_in_bytes: i64,
}

/// The content of one file version as the file record lists it: the file itself or its
/// signature.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileVersionFile {
    /// Waiting, complete or error.
    #[serde(default)]
    pub status: FileStatus,
    /// `simple` (one PUT of the whole content), `multipart` (parts), `queue` or `none`.
    #[serde(default)]
    pub category: Option<String>,
    /// `file` or `signature`.
    #[serde(default)]
    pub file_name: Option<String>,
    /// How many bytes the content has.
    #[serde(default)]
    pub size_in_bytes: i64,
    /// Where the content is, once [`FileVersionFile::status`] is complete.
    #[serde(default)]
    pub url: Option<String>,
    /// The upload the storage is assembling.
    #[serde(default)]
    pub upload_id: Option<String>,
    /// The hashes and the size the version was made with (on a signature).
    #[serde(default)]
    pub signature: Option<FileSignature>,
}

/// What a file version's content is, by hash: the API compares it with what arrives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSignature {
    /// The file the signature belongs to.
    #[serde(default)]
    pub file_id: Option<String>,
    /// `file` or `signature`.
    #[serde(default)]
    pub file_type: Option<String>,
    /// The content's length in bytes.
    #[serde(default)]
    pub file_size_in_bytes: Option<i64>,
    /// The MD5 of the content, base64.
    #[serde(default)]
    pub file_md5: Option<String>,
    /// The SHA-256 of the content, base64.
    #[serde(default)]
    pub file_sha256: Option<String>,
}

/// One version of a [`File`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileVersion {
    /// From 0 up: the first version is 0.
    #[serde(default)]
    pub version: i64,
    /// Waiting, complete or error.
    #[serde(default)]
    pub status: FileStatus,
    /// When the version was made.
    #[serde(default)]
    pub created_at: String,
    /// The content.
    #[serde(default)]
    pub file: FileVersionFile,
    /// The signature of the content (an upload of both: the API checks the signature against
    /// the file).
    #[serde(default)]
    pub signature: FileVersionFile,
}

/// A file: `POST /file`, `POST /file/{id}` and `GET /file/{id}`.
///
/// The versions are what an upload reads: the newest one's `file.url` is what an avatar record
/// refers to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    /// `file_...`.
    #[serde(default)]
    pub id: String,
    /// The name the file is listed under.
    #[serde(default)]
    pub name: String,
    /// The `usr_...` that made it.
    #[serde(default)]
    pub owner_id: String,
    /// The MIME type of the content.
    #[serde(default)]
    pub mime_type: String,
    /// The extension of the content (`.vrca`, `.png`, ...).
    #[serde(default)]
    pub extension: String,
    /// The tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Every version, oldest first.
    #[serde(default)]
    pub versions: Vec<FileVersion>,
    /// When the file was made.
    #[serde(default)]
    pub created_at: String,
    /// When it last changed.
    #[serde(default)]
    pub updated_at: String,
}

impl File {
    /// The newest version, which is the one an upload fills.
    #[must_use]
    pub fn latest(&self) -> Option<&FileVersion> {
        self.versions.last()
    }
}

/// What a file version holds while its content is still arriving
/// (`GET /file/{id}/{version}/file/status`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileVersionUploadStatus {
    /// The file the version belongs to.
    #[serde(default)]
    pub id: String,
    /// `file_...`, the same as [`FileVersionUploadStatus::id`].
    #[serde(default)]
    pub file_id: String,
    /// The version's number.
    #[serde(default)]
    pub version: i64,
    /// The number of the next part the API expects, from 1.
    #[serde(default)]
    pub next_part_number: i64,
    /// How many parts the version has.
    #[serde(default)]
    pub max_parts: i64,
    /// The parts that arrived.
    #[serde(default)]
    pub parts: Vec<UploadPart>,
    /// The ETags of the parts that arrived.
    #[serde(default)]
    pub etags: Vec<String>,
}

/// `PUT /file/{id}/{version}/{file,signature}/start`: where to PUT the content (or one part
/// of it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileUploadStart {
    /// The URL the content goes to (a part's URL when `partNumber` was given). Empty or
    /// missing when the API wants nothing more.
    #[serde(default)]
    pub url: Option<String>,
}

/// `POST /avatars`: a new avatar, before its bundle exists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAvatar {
    /// The name it is listed under.
    pub name: String,
    /// The description (sent even when empty, like the SDK does).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The status it gets.
    pub release_status: ReleaseStatus,
    /// The bundle's URL, when it is already uploaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unity_package_url: Option<String>,
    /// The image's URL, when it is already uploaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// The platform the bundle is for (`standalonewindows`, `android`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// The Unity version the bundle was made with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unity_version: Option<String>,
    /// The asset version of the bundle (1 for a new avatar).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_version: Option<i64>,
}

impl NewAvatar {
    /// A private avatar with this name and no bundle yet.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            tags: Vec::new(),
            release_status: ReleaseStatus::Private,
            unity_package_url: None,
            image_url: None,
            platform: None,
            unity_version: None,
            asset_version: None,
        }
    }
}

/// `PUT /avatars/{id}`: the fields to change. `None` is left out of the body, so the API keeps
/// what it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarPatch {
    /// The new name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The new description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The new tags (the whole list, not a change to it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The new status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_status: Option<ReleaseStatus>,
    /// The new image's URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// The new bundle's URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_url: Option<String>,
    /// The platform the new bundle is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// The Unity version the new bundle was made with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unity_version: Option<String>,
    /// The asset version of the new bundle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_version: Option<i64>,
}

/// `POST /file`: a new file record, before any version exists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFile {
    /// The name it is listed under.
    pub name: String,
    /// The MIME type of the content (`application/x-avatar`, `image/png`, ...).
    pub mime_type: String,
    /// The extension of the content (`.vrca`, `.png`, ...), when the API should know it
    /// before the first version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension: Option<String>,
    /// The tag, when the file wants one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl NewFile {
    /// A file with this name and MIME type and no content yet.
    #[must_use]
    pub fn new(name: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mime_type: mime_type.into(),
            extension: None,
            tag: None,
        }
    }
}

/// `POST /file/{id}`: the next version of a file, with the hashes of the content that will
/// arrive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFileVersion {
    /// The MD5 of the signature, base64.
    pub signature_md5: String,
    /// How many bytes the signature has.
    pub signature_size_in_bytes: i64,
    /// The MD5 of the content, base64.
    pub file_md5: String,
    /// How many bytes the content has.
    pub file_size_in_bytes: i64,
}

/// `GET /avatars`: whose avatars, which page, in what order.
///
/// [`AvatarQuery::mine`] is the listing an upload wants — the caller's own, every status,
/// newest first, 100 at a time — and the methods after it change one field each:
///
/// ```
/// use vrchat_toolkit_api::AvatarQuery;
///
/// let second = AvatarQuery::mine().limit(100).offset(100);
/// assert_eq!(second.pairs()[2], ("offset", "100".to_string()));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarQuery {
    /// `me`, or a `usr_...`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// How many to ask for at most (100 is the API's own limit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
    /// How many to skip (the page number times [`AvatarQuery::n`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// One status, or [`ReleaseStatus::All`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_status: Option<ReleaseStatus>,
    /// The field to sort by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<AvatarSort>,
    /// The direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
}

impl AvatarQuery {
    /// The caller's own avatars, every status, newest first, 100 at a time.
    #[must_use]
    pub fn mine() -> Self {
        Self {
            user: Some("me".to_string()),
            n: Some(100),
            offset: Some(0),
            release_status: Some(ReleaseStatus::All),
            sort: Some(AvatarSort::Created),
            order: Some(Order::Descending),
        }
    }

    /// Ask for at most this many.
    #[must_use]
    pub fn limit(mut self, n: u32) -> Self {
        self.n = Some(n);
        self
    }

    /// Skip this many (the page times the limit).
    #[must_use]
    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// The field to sort by.
    #[must_use]
    pub fn sort(mut self, sort: AvatarSort) -> Self {
        self.sort = Some(sort);
        self
    }

    /// The direction.
    #[must_use]
    pub fn order(mut self, order: Order) -> Self {
        self.order = Some(order);
        self
    }

    /// One status, or [`ReleaseStatus::All`].
    #[must_use]
    pub fn release_status(mut self, status: ReleaseStatus) -> Self {
        self.release_status = Some(status);
        self
    }

    /// Whose avatars: `me`, or a `usr_...`.
    #[must_use]
    pub fn user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into());
        self
    }

    /// The query as the API names it, in the order the API's clients write it, with the fields
    /// that are set only.
    #[must_use]
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = Vec::new();
        if let Some(user) = &self.user {
            pairs.push(("user", user.clone()));
        }
        if let Some(n) = self.n {
            pairs.push(("n", n.to_string()));
        }
        if let Some(offset) = self.offset {
            pairs.push(("offset", offset.to_string()));
        }
        if let Some(status) = self.release_status {
            pairs.push(("releaseStatus", status.as_str().to_string()));
        }
        if let Some(sort) = self.sort {
            pairs.push(("sort", sort.as_str().to_string()));
        }
        if let Some(order) = self.order {
            pairs.push(("order", order.as_str().to_string()));
        }
        pairs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_statuses_are_the_spelling_the_api_uses() {
        assert_eq!(ReleaseStatus::Private.as_str(), "private");
        assert_eq!(ReleaseStatus::All.as_str(), "all");
        assert_eq!(
            serde_json::to_string(&ReleaseStatus::Hidden).unwrap(),
            "\"hidden\""
        );
    }

    #[test]
    fn a_file_status_this_crate_does_not_name_still_decodes() {
        let status: FileStatus = serde_json::from_str("\"processing\"").unwrap();
        assert_eq!(status, FileStatus::Unknown);
    }

    #[test]
    fn a_patch_leaves_out_what_it_does_not_change() {
        let patch = AvatarPatch {
            image_url: Some("https://files/a.png".to_string()),
            ..AvatarPatch::default()
        };
        assert_eq!(
            serde_json::to_string(&patch).unwrap(),
            r#"{"imageUrl":"https://files/a.png"}"#
        );
    }

    #[test]
    fn a_query_is_the_listing_an_upload_wants() {
        let pairs = AvatarQuery::mine().limit(100).offset(100).pairs();
        assert_eq!(
            pairs,
            vec![
                ("user", "me".to_string()),
                ("n", "100".to_string()),
                ("offset", "100".to_string()),
                ("releaseStatus", "all".to_string()),
                ("sort", "created".to_string()),
                ("order", "descending".to_string()),
            ]
        );
    }

    #[test]
    fn the_newest_version_is_the_last_one() {
        let file: File = serde_json::from_str(
            r#"{"id":"file_a","versions":[{"version":0},{"version":1,"status":"complete"}]}"#,
        )
        .unwrap();
        assert_eq!(file.latest().unwrap().version, 1);
        assert_eq!(file.latest().unwrap().status, FileStatus::Complete);
    }
}

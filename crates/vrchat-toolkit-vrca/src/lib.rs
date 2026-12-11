//! The VRChat avatar ID a `.vrca` carries, and how to rewrite it.
//!
//! VRChat's scan fails a bundle whose embedded ID differs from the avatar record it is uploaded to.
//! The ID appears as plain ASCII in a handful of places (the `PipelineManager`'s `blueprintId` and
//! the prefab / asset names), always the same 41 bytes long ([`AVATAR_ID_LEN`]), so it can be
//! replaced in place: nothing after it moves, and the parsed objects never have to be written back.
//!
//! The catch is Unity's serialized-file name: `CAB-` plus the MD4 of the bundle name, which
//! contains the ID ([`cab_name`]). The scan checks it, so it has to be recomputed too, and it is
//! referenced from the block table and from every streaming path (`archive:/CAB-.../CAB-....resS`).
//! [`rewrite`] does both, then verifies the rewritten stream before it is packed again.
//!
//! ```no_run
//! # fn run(bytes: &[u8]) -> anyhow::Result<()> {
//! let options = vrchat_toolkit_vrca::Options {
//!     new_id: Some("avtr_a842745c-9feb-445f-94ac-e6bc73f5b39e".to_owned()),
//!     ..vrchat_toolkit_vrca::Options::default()
//! };
//! let (bytes, report) = vrchat_toolkit_vrca::rewrite(bytes, &options)?;
//! println!("{} -> {}", report.old_id, report.new_id);
//! # Ok(())
//! # }
//! ```

use anyhow::Result;
use md4::{Digest, Md4};
use unity_asset_io::Bundle;

mod container;
pub mod fixtures;

/// The length of an avatar ID: `avtr_` followed by a UUID, 41 ASCII bytes, the same length for
/// every avatar, which is what lets the bundle be rewritten in place without moving anything.
pub const AVATAR_ID_LEN: usize = 41;

const CAB_PREFIX: &str = "CAB-";
const CAB_LEN: usize = 36; // "CAB-" + 32 hex digits
const BUNDLE_NAME_PREFIX: &str = "prefab-id-v1_";
const BUNDLE_NAME_SUFFIX: &str = ".prefab.unity3d";

/// `avtr_` followed by a UUID: 41 ASCII bytes, lower-case hex and the dashes of a UUID.
pub fn is_avatar_id(id: &str) -> bool {
    is_avatar_id_bytes(id.as_bytes())
}

/// Whether these bytes are an avatar ID (see [`is_avatar_id`]).
fn is_avatar_id_bytes(b: &[u8]) -> bool {
    if b.len() != AVATAR_ID_LEN || &b[..5] != b"avtr_" {
        return false;
    }
    b[5..].iter().enumerate().all(|(i, c)| {
        if matches!(i, 8 | 13 | 18 | 23) {
            *c == b'-'
        } else {
            c.is_ascii_digit() || (b'a'..=b'f').contains(c)
        }
    })
}

/// The bytes as lower-case hex, two digits per byte.
pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{:02x}", b)).collect()
}

/// `CAB-` + MD4 of `prefab-id-v1_<avatar id>_<build number>.prefab.unity3d`, as hex.
///
/// This is how Unity names the serialized file inside the bundle, and the name the scan expects.
pub fn cab_name(avatar_id: &str, build_number: &str) -> String {
    let name = format!(
        "{}{}_{}{}",
        BUNDLE_NAME_PREFIX, avatar_id, build_number, BUNDLE_NAME_SUFFIX
    );
    format!("{}{}", CAB_PREFIX, hex(&Md4::digest(name.as_bytes())))
}

/// The platform an avatar bundle was built for.
///
/// Read from the target platform in the header of the bundle's serialized file (Unity's
/// `BuildTarget`). The VRChat API spells the first of them `standalonewindows`; [`Platform::name`]
/// is the spelling a person reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// `BuildTarget` 5 or 19: the PC build.
    Windows,
    /// `BuildTarget` 13.
    Android,
    /// `BuildTarget` 9.
    Ios,
}

impl Platform {
    /// The name of the platform as a person reads and writes it.
    pub fn name(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Android => "android",
            Platform::Ios => "ios",
        }
    }
}

/// The platform the bundle was built for, read from the target platform in the header of its
/// serialized file (Unity's `BuildTarget`: 5 and 19 Windows, 13 Android, 9 iOS). `None` when the
/// bundle cannot be read, the file has no such header, or it names another platform.
pub fn platform(bytes: &[u8]) -> Option<Platform> {
    let bundle = container::open(bytes).ok()?;
    let contents = container::contents(&bundle);
    // the serialized file is the node without an extension (`CAB-<hash>`); the others are `.resS`, `.resource`
    let node = bundle.nodes().iter().find(|n| !n.path.contains('.'))?;
    target_platform(
        contents.get(node.offset as usize..node.offset.checked_add(node.size)? as usize)?,
    )
}

/// [`platform`] for the bytes of the serialized file.
fn target_platform(file: &[u8]) -> Option<Platform> {
    let (at, little) = target_field(file)?;
    let raw: [u8; 4] = file.get(at..at + 4)?.try_into().ok()?;
    from_build_target(if little {
        i32::from_le_bytes(raw)
    } else {
        i32::from_be_bytes(raw)
    })
}

fn from_build_target(target: i32) -> Option<Platform> {
    match target {
        5 | 19 => Some(Platform::Windows),
        13 => Some(Platform::Android),
        9 => Some(Platform::Ios),
        _ => None,
    }
}

/// Where the 4-byte target platform is in a serialized file, and whether it is little endian.
fn target_field(file: &[u8]) -> Option<(usize, bool)> {
    let version = u32::from_be_bytes(file.get(8..12)?.try_into().ok()?);
    if version < 8 {
        return None;
    }
    let little = *file.get(16)? == 0;
    // 16 bytes of sizes, the endianness byte and 3 reserved; from version 22 an extended size header follows (28 bytes)
    let mut at = if version >= 22 { 48 } else { 20 };
    // the Unity version: a NUL-terminated string
    at += file.get(at..)?.iter().position(|&b| b == 0)? + 1;
    Some((at, little))
}

/// The nil UUID as an avatar ID: what [`write_id`] writes when the ID is cleared.
///
/// The ID is 41 bytes in the bundle, and the bundle's name and so its `CAB-` name are made from
/// it, so clearing it to nothing would change the name's length and with it every offset in the
/// file. Writing the nil UUID instead keeps the length, and every reader can tell it apart from a
/// real avatar by it being all zeroes.
pub const NIL_AVATAR_ID: &str = "avtr_00000000-0000-0000-0000-000000000000";

/// The one avatar ID the bundle belongs to, or `None` when it holds none.
///
/// A bundle without an ID is a state, not a failure: a tool that stripped the name, or a build
/// whose blueprint id was never set, leaves the strings empty, which the format allows. The nil
/// UUID ([`NIL_AVATAR_ID`]) is reported the same way, as no ID at all. What is still an error is a
/// bundle that holds two different IDs: then the caller has to decide which avatar it stands for
/// before anything is rewritten.
pub fn avatar_id(bytes: &[u8]) -> Result<Option<String>> {
    let bundle = container::open(bytes)?;
    Ok(embedded_id(&bundle)?.filter(|id| id != NIL_AVATAR_ID))
}

/// Whether the bundle carries the nil UUID ([`NIL_AVATAR_ID`]) rather than no ID at all.
pub fn avatar_id_is_nil(bytes: &[u8]) -> Result<bool> {
    let bundle = container::open(bytes)?;
    Ok(embedded_id(&bundle)?.is_some_and(|id| id == NIL_AVATAR_ID))
}

/// [`avatar_id`] for a bundle that was already parsed: the bytes as they stand, nil UUID included.
fn embedded_id(bundle: &Bundle) -> Result<Option<String>> {
    let data = container::contents(bundle);
    let mut ids = std::collections::BTreeSet::new();
    for at in find_ids(&data) {
        ids.insert(String::from_utf8_lossy(&data[at..at + AVATAR_ID_LEN]).into_owned());
    }
    let mut ids = ids.into_iter();
    match (ids.next(), ids.next()) {
        (Some(id), None) => Ok(Some(id)),
        (None, _) => Ok(None),
        (Some(a), Some(b)) => Err(anyhow::anyhow!(
            "the bundle holds more than one avatar ID ({}, {}, ...)",
            a,
            b
        )),
    }
}

/// Every avatar ID in `data`, as byte offsets.
fn find_ids(data: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = find(data, b"avtr_", from) {
        if data
            .get(at..at + AVATAR_ID_LEN)
            .is_some_and(is_avatar_id_bytes)
        {
            found.push(at);
            from = at + AVATAR_ID_LEN;
        } else {
            from = at + 1;
        }
    }
    found
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = needle[0];
    let mut i = from;
    while i + needle.len() <= data.len() {
        let pos = i + data[i..=data.len() - needle.len()]
            .iter()
            .position(|b| *b == first)?;
        if &data[pos..pos + needle.len()] == needle {
            return Some(pos);
        }
        i = pos + 1;
    }
    None
}

/// The build number in `prefab-id-v1_<id>_<digits>.prefab.unity3d`.
fn find_build_number(data: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(at) = find(data, BUNDLE_NAME_PREFIX.as_bytes(), from) {
        let id_at = at + BUNDLE_NAME_PREFIX.len();
        let after = id_at + AVATAR_ID_LEN;
        if data.get(id_at..after).is_some_and(is_avatar_id_bytes) && data.get(after) == Some(&b'_')
        {
            let digits: Vec<u8> = data[after + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .copied()
                .collect();
            let tail = &data[after + 1 + digits.len()..];
            if !digits.is_empty() && tail.starts_with(BUNDLE_NAME_SUFFIX.as_bytes()) {
                return Some(String::from_utf8_lossy(&digits).into_owned());
            }
        }
        from = at + 1;
    }
    None
}

fn replace_all(data: &mut [u8], from: &[u8], to: &[u8]) -> usize {
    debug_assert_eq!(from.len(), to.len());
    let mut count = 0;
    let mut pos = 0;
    while let Some(at) = find(data, from, pos) {
        data[at..at + to.len()].copy_from_slice(to);
        pos = at + to.len();
        count += 1;
    }
    count
}

fn count(data: &[u8], needle: &[u8]) -> usize {
    let mut n = 0;
    let mut pos = 0;
    while let Some(at) = find(data, needle, pos) {
        n += 1;
        pos = at + needle.len();
    }
    n
}

/// What [`rewrite`] should write.
#[derive(Debug, Clone)]
pub struct Options {
    /// The ID to write. `None` keeps the bundle's own ID and only re-encodes it.
    pub new_id: Option<String>,
    /// Merge the blocks into the single LZMA block Unity produces. Without it only the blocks
    /// that had to change are re-encoded.
    pub single_block: bool,
    /// The LZMA preset the changed blocks are packed with (0 fastest and biggest .. 9 slowest
    /// and smallest); anything above 9 counts as 9. Bundle writes use 2.
    pub lzma_preset: u32,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            new_id: None,
            single_block: false,
            lzma_preset: container::DEFAULT_PRESET,
        }
    }
}

/// What [`rewrite`] did: the IDs, the `CAB-` names, the build number and how much was replaced.
#[derive(Debug, Clone)]
pub struct Report {
    /// The ID the bundle held.
    pub old_id: String,
    /// The ID it holds now (the same one when [`Options::new_id`] was `None`).
    pub new_id: String,
    /// The `CAB-` name before the rewrite; known when the ID changed.
    pub old_cab: Option<String>,
    /// The `CAB-` name after the rewrite; known when the ID changed.
    pub new_cab: Option<String>,
    /// The build number in the bundle's name; known when the ID changes.
    pub build_number: Option<String>,
    /// How many times the ID was replaced in the stream.
    pub id_replacements: usize,
    /// How many times a `CAB-` name was replaced in the stream and in the node names.
    pub cab_replacements: usize,
    /// Whether the ID was cleared: the bundle now carries the nil UUID ([`NIL_AVATAR_ID`]).
    pub cleared: bool,
}

/// Rewrite the avatar ID (and with it the `CAB-` name) of a `.vrca`, and write the bundle back.
///
/// The ID and the `CAB-` name are replaced where they stand, in the bytes of the data stream
/// themselves: the objects that hold them are not parsed, and a name is the same length
/// everywhere, so the layout does not move. The rewritten stream is checked before it is packed
/// again ([`Report`] says what was replaced); the blocks are the source's own, and only the ones
/// that changed are compressed again, unless [`Options::single_block`] merges them.
pub fn rewrite(bytes: &[u8], options: &Options) -> Result<(Vec<u8>, Report)> {
    let bundle = container::open(bytes)?;
    let old_id = embedded_id(&bundle)?.ok_or_else(|| {
        anyhow::anyhow!(
            "the bundle holds no avatar ID to rewrite in place: give it one with write_id"
        )
    })?;
    let new_id = options.new_id.clone().unwrap_or_else(|| old_id.clone());
    if !is_avatar_id_bytes(new_id.as_bytes()) {
        anyhow::bail!("not an avatar ID: {}", new_id);
    }
    let changing = new_id != old_id;

    let mut report = Report {
        old_id: old_id.clone(),
        new_id: new_id.clone(),
        old_cab: None,
        new_cab: None,
        build_number: None,
        id_replacements: 0,
        cab_replacements: 0,
        cleared: new_id == NIL_AVATAR_ID,
    };

    let mut stream = container::contents(&bundle);
    let mut nodes: Vec<(u64, u64, u32, String)> = bundle
        .nodes()
        .iter()
        .map(|n| (n.offset, n.size, n.flags, n.path.clone()))
        .collect();
    let build_number = find_build_number(&stream);
    if changing {
        let build_number = build_number.ok_or_else(|| {
            anyhow::anyhow!(
                "no `prefab-id-v1_<id>_<build>.prefab.unity3d` name found in the bundle"
            )
        })?;
        let old_cab = bundle
            .nodes()
            .iter()
            .map(|n| n.path.as_str())
            .find(|p| p.len() == CAB_LEN && p.starts_with(CAB_PREFIX))
            .ok_or_else(|| anyhow::anyhow!("no CAB-... node found in the bundle"))?
            .to_string();
        let expected = cab_name(&old_id, &build_number);
        if expected != old_cab {
            log::warn!(
                "the bundle's CAB name {} is not the MD4 of its bundle name ({}); patching anyway",
                old_cab,
                expected
            );
        }
        let new_cab = cab_name(&new_id, &build_number);

        // The ID and the CAB name are rewritten where they stand, in the bytes themselves (the objects that
        // hold them are not parsed: a name is the same length everywhere, so the layout does not move).
        report.id_replacements += replace_all(&mut stream, old_id.as_bytes(), new_id.as_bytes());
        report.cab_replacements += replace_all(&mut stream, old_cab.as_bytes(), new_cab.as_bytes());
        for (_, _, _, path) in &mut nodes {
            if path.contains(&old_cab) {
                *path = path.replace(&old_cab, &new_cab);
                report.cab_replacements += 1;
            }
        }
        report.build_number = Some(build_number);
        report.old_cab = Some(old_cab);
        report.new_cab = Some(new_cab);
    } else {
        // Nothing to rewrite; `single_block` below still re-encodes.
        report.id_replacements = count(&stream, old_id.as_bytes());
    }

    // Check the rewritten contents before they are encoded: nothing of the old ID
    // may be left, and the new one has to be where the old one was. The encoded
    // file is not read back; it is the same blocks, packed.
    let leftover_ids = if changing {
        count(&stream, old_id.as_bytes())
    } else {
        0
    };
    let leftover_cabs = report
        .old_cab
        .as_ref()
        .map_or(0, |c| count(&stream, c.as_bytes()));
    let new_ids = count(&stream, new_id.as_bytes());
    if leftover_ids != 0 || leftover_cabs != 0 || new_ids != report.id_replacements {
        anyhow::bail!(
            "verification failed: {} old IDs and {} old CAB names remain, {} of {} new IDs present",
            leftover_ids,
            leftover_cabs,
            new_ids,
            report.id_replacements
        );
    }

    // The blocks are rebuilt from the stream and the nodes that go with it: one block for
    // `single_block`, the source's block size otherwise.
    let block_size = if options.single_block {
        0
    } else {
        container::kept(&bundle, options.lzma_preset).block_size
    };
    Ok((
        container::assemble(&bundle, &nodes, &stream, block_size, options.lzma_preset)?,
        report,
    ))
}

/// Write an avatar ID into a bundle, or clear the one it holds.
///
/// `None` clears it: the nil UUID ([`NIL_AVATAR_ID`]) is written where the ID stands, so the name
/// keeps its length and the file is patched in place by [`rewrite`], exactly like a rewrite to
/// another real ID. `Some(id)` writes that ID, which also works on a cleared bundle.
///
/// A bundle whose ID is not there at all cannot be given one: the name would have to grow, and
/// every object after it would move. That is refused with a message saying so rather than written
/// wrong.
pub fn write_id(bytes: &[u8], new_id: Option<&str>) -> Result<(Vec<u8>, Report)> {
    write_id_with(bytes, new_id, &Options::default())
}

/// [`write_id`] with the block layout of [`Options`] (`single_block`, `lzma_preset`).
///
/// [`Options::new_id`] is ignored: `new_id` is the one place the ID is decided here.
pub fn write_id_with(
    bytes: &[u8],
    new_id: Option<&str>,
    options: &Options,
) -> Result<(Vec<u8>, Report)> {
    let target = new_id.unwrap_or(NIL_AVATAR_ID);
    if !is_avatar_id_bytes(target.as_bytes()) {
        anyhow::bail!("not an avatar ID: {}", target);
    }
    if embedded_id(&container::open(bytes)?)?.is_none() {
        anyhow::bail!(
            "the bundle holds no avatar ID, so there is nothing of the same length to replace: \
             giving it one would make its name longer and move every object after it (not \
             supported); only a bundle that still carries an ID, or the nil one, can be written"
        );
    }
    rewrite(
        bytes,
        &Options {
            new_id: Some(target.to_owned()),
            ..options.clone()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{android_avatar_bundle, avatar_bundle, NEW, OLD};

    #[test]
    fn cab_name_matches_names_seen_in_real_bundles() {
        // (avatar id, build number) -> the CAB name Unity gave the bundle.
        assert_eq!(
            cab_name("avtr_cc1a3392-ee10-4d82-a827-10486705f94f", "8164329042"),
            "CAB-18664e69226509bfd904030af0e5ac1b"
        );
        assert_eq!(
            cab_name("avtr_cc1a3392-ee10-4d82-a827-10486705f94f", "6528992771"),
            "CAB-2d7a132f2afd9ea320179d54cd288f44"
        );
        assert_eq!(
            cab_name("avtr_6f944bdf-a06b-4fc6-8e27-710975b7c134", "1988424917"),
            "CAB-cdae7b61fe37b34ddc380d7bed7d2f0b"
        );
    }

    #[test]
    fn the_platform_is_the_target_in_the_serialized_file_header() {
        use crate::fixtures::serialized_file;
        for version in [17, 22] {
            for little in [true, false] {
                assert_eq!(
                    target_platform(&serialized_file(version, little, 19)),
                    Some(Platform::Windows)
                );
                assert_eq!(
                    target_platform(&serialized_file(version, little, 13)),
                    Some(Platform::Android)
                );
                assert_eq!(
                    target_platform(&serialized_file(version, little, 9)),
                    Some(Platform::Ios)
                );
                assert_eq!(target_platform(&serialized_file(version, little, 2)), None);
            }
        }
        assert_eq!(target_platform(b"short"), None);
    }

    #[test]
    fn the_platform_comes_from_the_bundle() {
        // The plain fixture carries no serialized-file header, so it names no platform.
        assert_eq!(platform(&avatar_bundle()), None);
        assert_eq!(platform(&android_avatar_bundle()), Some(Platform::Android));
        assert_eq!(platform(b"not a bundle"), None);
    }

    #[test]
    fn the_avatar_id_of_a_fixture_bundle_is_the_one_it_was_built_with() {
        assert_eq!(avatar_id(&avatar_bundle()).unwrap().as_deref(), Some(OLD));
        assert_eq!(
            avatar_id(&android_avatar_bundle()).unwrap().as_deref(),
            Some(OLD)
        );
    }

    #[test]
    fn rewrites_id_and_cab_name_everywhere() {
        let (out, report) = rewrite(
            &avatar_bundle(),
            &Options {
                new_id: Some(NEW.into()),
                single_block: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(report.old_id, OLD);
        assert_eq!(report.new_id, NEW);
        assert_eq!(report.id_replacements, 2);
        // two in each archive path, plus the two node names
        assert_eq!(report.cab_replacements, 6);
        assert_eq!(
            report.new_cab.as_deref(),
            Some(cab_name(NEW, "8164329042").as_str())
        );
        assert_eq!(report.build_number.as_deref(), Some("8164329042"));

        let parsed = container::open(&out).unwrap();
        assert_eq!(parsed.blocks().len(), 1);
        assert!(parsed
            .nodes()
            .iter()
            .all(|n| n.path.starts_with(report.new_cab.as_ref().unwrap())));
        assert_eq!(embedded_id(&parsed).unwrap().as_deref(), Some(NEW));
    }

    #[test]
    fn a_rewritten_bundle_reads_back_with_the_new_id() {
        let (out, _) = rewrite(
            &avatar_bundle(),
            &Options {
                new_id: Some(NEW.into()),
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(avatar_id(&out).unwrap().as_deref(), Some(NEW));
    }

    #[test]
    fn keeping_the_id_only_re_encodes() {
        let original = avatar_bundle();
        let (out, report) = rewrite(
            &original,
            &Options {
                new_id: None,
                single_block: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(report.old_id, report.new_id);
        assert_eq!(
            container::contents(&container::open(&out).unwrap()),
            container::contents(&container::open(&original).unwrap())
        );
    }

    #[test]
    fn untouched_layout_is_kept_without_merging() {
        let (out, _) = rewrite(
            &avatar_bundle(),
            &Options {
                new_id: Some(NEW.into()),
                single_block: false,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(container::open(&out).unwrap().blocks().len(), 2);
    }

    #[test]
    fn rejects_a_malformed_id() {
        let err = rewrite(
            &avatar_bundle(),
            &Options {
                new_id: Some("avtr_nope".into()),
                single_block: true,
                ..Options::default()
            },
        );
        assert!(err.is_err());
        assert_eq!(err.unwrap_err().to_string(), "not an avatar ID: avtr_nope");
    }

    #[test]
    fn finds_the_build_number() {
        let name = format!("xx prefab-id-v1_{}_123456.prefab.unity3d yy", OLD);
        assert_eq!(
            find_build_number(name.as_bytes()).as_deref(),
            Some("123456")
        );
        assert_eq!(find_build_number(b"nothing here"), None);
    }

    #[test]
    fn a_bundle_without_an_id_says_so() {
        let empty = fixtures::sample_bundle(b"nothing here", b"nor here");
        let bytes = empty
            .to_bytes(&container::kept(&empty, container::DEFAULT_PRESET))
            .unwrap();
        assert_eq!(avatar_id(&bytes).unwrap(), None);
        assert!(!avatar_id_is_nil(&bytes).unwrap());
        // Nothing of the same length stands there, so there is nothing to replace in place.
        let err = write_id(&bytes, Some(NEW)).unwrap_err().to_string();
        assert!(err.contains("holds no avatar ID"), "{err}");
    }

    #[test]
    fn the_unity6_fixture_keeps_its_table_at_the_end() {
        // The flag is what makes `container::assemble` write the table after the blocks, so the
        // fixture has to carry it all the way through and the written bundle has to keep it.
        let bytes = fixtures::unity6_avatar_bundle();
        assert_ne!(container::open(&bytes).unwrap().header().flags & 0x80, 0);
        let (out, _) = write_id(&bytes, Some(NEW)).unwrap();
        assert_ne!(container::open(&out).unwrap().header().flags & 0x80, 0);
        assert_eq!(avatar_id(&out).unwrap().as_deref(), Some(NEW));
        assert_eq!(platform(&out), Some(Platform::Windows));
    }

    #[test]
    fn clearing_writes_the_nil_uuid_and_leaves_every_object_alone() {
        let original = avatar_bundle();
        let (cleared, report) = write_id(&original, None).unwrap();
        assert!(report.cleared);
        assert_eq!(report.old_id, OLD);
        assert_eq!(report.new_id, NIL_AVATAR_ID);
        // The ID is reported as none, by both routes.
        assert_eq!(avatar_id(&cleared).unwrap(), None);
        assert!(avatar_id_is_nil(&cleared).unwrap());
        // The name kept its length, so the CAB name follows it and the stream differs only in the
        // names that were replaced.
        assert_eq!(
            report.id_replacements,
            count(
                &container::contents(&container::open(&original).unwrap()),
                OLD.as_bytes()
            )
        );
        assert!(report.cab_replacements > 0);
        assert_eq!(
            count(
                &container::contents(&container::open(&cleared).unwrap()),
                NIL_AVATAR_ID.as_bytes()
            ),
            report.id_replacements
        );
    }

    #[test]
    fn a_cleared_bundle_takes_its_id_back() {
        let original = avatar_bundle();
        let (cleared, _) = write_id(&original, None).unwrap();
        let (back, report) = write_id(&cleared, Some(OLD)).unwrap();
        assert!(!report.cleared);
        assert_eq!(avatar_id(&back).unwrap().as_deref(), Some(OLD));
        // The data stream is the one the original held: clearing and restoring only touch the names.
        assert_eq!(
            container::contents(&container::open(&back).unwrap()),
            container::contents(&container::open(&original).unwrap())
        );
    }
}

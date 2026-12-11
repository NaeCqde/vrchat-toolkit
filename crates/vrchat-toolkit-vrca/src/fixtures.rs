//! Bundles built from scratch, for tests and examples.
//!
//! `unity-asset-io` writes a bundle back from one it has parsed, so a synthetic bundle has to be a
//! real UnityFS container: a header, an `LZ4HC` block table, and the nodes the caller needs. The
//! one here is the shape Unity writes for an avatar (version 8, `LZMA` blocks, the block table
//! compressed), with the serialized file as the first node and the `.resS` as the second.
//!
//! [`avatar_bundle`] and [`android_avatar_bundle`] are laid out the way a real one is — the ID in a
//! few places, the `CAB-` name in the block table and in the streaming paths — so a rewrite has
//! something to rewrite.

use crate::container;
use unity_asset_io::Bundle;

/// The avatar ID [`avatar_bundle`] was built with.
pub const OLD: &str = "avtr_cc1a3392-ee10-4d82-a827-10486705f94f";

/// Another avatar ID, for rewriting [`OLD`] to.
pub const NEW: &str = "avtr_a842745c-9feb-445f-94ac-e6bc73f5b39e";

/// The name the synthetic bundles give their serialized file; the nodes built on it say `CAB-...`.
const CAB: &str = "CAB-0123456789abcdef0123456789abcdef";

const FLAG_INFO_LZ4HC: u32 = 3;
const FLAG_HAS_DIRECTORY: u32 = 0x40;
const FLAG_INFO_AT_END: u32 = 0x80;
const FLAG_BLOCK_STREAMED: u16 = 0x40;
const FLAG_BLOCK_LZMA: u16 = 1;

/// A bundle laid out the way a real avatar bundle is: the ID in a few places, the `CAB-` name in the
/// block table and in the streaming paths, and a serialized-file header that says Windows.
pub fn avatar_bundle() -> Vec<u8> {
    bundle_for(None)
}

/// [`avatar_bundle`] with a serialized file header that says it was built for Android.
pub fn android_avatar_bundle() -> Vec<u8> {
    bundle_for(Some(serialized_file(17, true, 13)))
}

/// [`avatar_bundle`] laid out the way Unity 6 writes it: the block table at the end of the file
/// (flag `0x80`) and the table itself stored uncompressed.
pub fn unity6_avatar_bundle() -> Vec<u8> {
    bundle_for_with(Some(serialized_file(17, true, 19)), true)
}

/// The serialized-file header `version` writes: 8 bytes of zeros, the version, 4 bytes, the
/// endianness byte and 3 reserved, the extended size header from version 22, the Unity version as a
/// NUL-terminated string, then the 4-byte target platform.
pub(crate) fn serialized_file(version: u32, little: bool, target: i32) -> Vec<u8> {
    let mut f = vec![0u8; 8];
    f.extend(version.to_be_bytes());
    f.extend([0u8; 4]);
    f.extend([if little { 0 } else { 1 }, 0, 0, 0]);
    if version >= 22 {
        f.extend([0u8; 28]);
    }
    f.extend(b"2022.3.22f1\0");
    f.extend(if little {
        target.to_le_bytes()
    } else {
        target.to_be_bytes()
    });
    f
}

fn bundle_for(header: Option<Vec<u8>>) -> Vec<u8> {
    bundle_for_with(header, false)
}

fn bundle_for_with(header: Option<Vec<u8>>, info_at_end: bool) -> Vec<u8> {
    let cab = crate::cab_name(OLD, "8164329042");
    let mut first = header.unwrap_or_default();
    first.extend_from_slice(b"\x00\x00\x00\x29");
    first.extend_from_slice(OLD.as_bytes());
    first.extend_from_slice(format!("prefab-id-v1_{}_8164329042.prefab.unity3d", OLD).as_bytes());
    first.extend_from_slice(format!("archive:/{}/{}.resS", cab, cab).as_bytes());
    first.extend_from_slice(&[9; 4000]);
    let mut second = vec![5u8; 3000];
    second.extend_from_slice(format!("archive:/{}/{}.resource", cab, cab).as_bytes());

    let bytes = sample_bundle_layout(&cab, &first, &second, info_at_end);
    if info_at_end {
        return bytes;
    }
    let bundle = Bundle::from_vec_unparsed(bytes).expect("the test bundle reads back");
    bundle
        .to_bytes(&container::kept(&bundle, container::DEFAULT_PRESET))
        .expect("the fixture bundle writes back")
}

/// A small bundle of the shape Unity writes: version 8, an `LZ4HC` block table, one `LZMA` block per
/// argument (so the tests also cover merging), `first` as the serialized file and `second` as the
/// `.resS` next to it.
pub fn sample_bundle(first: &[u8], second: &[u8]) -> Bundle {
    sample_bundle_named(CAB, first, second)
}

/// The same bundle, with `cab` in place of the default name in the node names (Unity names them
/// after the archive).
pub fn sample_bundle_named(cab: &str, first: &[u8], second: &[u8]) -> Bundle {
    Bundle::from_vec_unparsed(sample_bundle_layout(cab, first, second, false))
        .expect("the test bundle reads back")
}

/// [`sample_bundle_named`], with the block table at the end of the file when `info_at_end` (what
/// Unity 6 writes) and stored uncompressed with it.
fn sample_bundle_layout(cab: &str, first: &[u8], second: &[u8], info_at_end: bool) -> Vec<u8> {
    let settings = unity_asset_io::LzmaSettings::new(2, 2 << 20);
    let flags = FLAG_BLOCK_STREAMED | FLAG_BLOCK_LZMA;
    let mut blocks = Vec::new();
    for data in [first, second] {
        let packed = unity_asset_io::lzma::compress(data, settings).expect("the blocks compress");
        blocks.push((data.len(), packed));
    }
    let nodes = [
        // Not flagged as a SerializedFile: the library parses those when it opens a bundle, and the files the
        // tests build are synthetic, so nothing here has to be a real one.
        (0u64, first.len() as u64, 0u32, cab.to_string()),
        (
            first.len() as u64,
            second.len() as u64,
            0,
            format!("{}.resS", cab),
        ),
    ];

    let mut info = Vec::new();
    info.extend_from_slice(&[7; 16]);
    info.extend_from_slice(&(blocks.len() as u32).to_be_bytes());
    for (raw, packed) in &blocks {
        info.extend_from_slice(&(*raw as u32).to_be_bytes());
        info.extend_from_slice(&(packed.len() as u32).to_be_bytes());
        info.extend_from_slice(&flags.to_be_bytes());
    }
    info.extend_from_slice(&(nodes.len() as u32).to_be_bytes());
    for (offset, size, node_flags, path) in &nodes {
        info.extend_from_slice(&offset.to_be_bytes());
        info.extend_from_slice(&size.to_be_bytes());
        info.extend_from_slice(&node_flags.to_be_bytes());
        info.extend_from_slice(path.as_bytes());
        info.push(0);
    }
    // Unity 6 keeps the table at the end and stores it raw; the other layout compresses it in front
    // of the blocks.
    let (header_flags, info_packed) = if info_at_end {
        (FLAG_HAS_DIRECTORY | FLAG_INFO_AT_END, info.clone())
    } else {
        (
            FLAG_INFO_LZ4HC | FLAG_HAS_DIRECTORY,
            lz4_flex::block::compress(&info),
        )
    };

    let mut out = Vec::new();
    out.extend_from_slice(b"UnityFS\0");
    out.extend_from_slice(&8u32.to_be_bytes());
    out.extend_from_slice(b"5.x.x\0");
    out.extend_from_slice(b"2022.3.22f1\0");
    let size_at = out.len();
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&(info_packed.len() as u32).to_be_bytes());
    out.extend_from_slice(&(info.len() as u32).to_be_bytes());
    out.extend_from_slice(&header_flags.to_be_bytes());
    while !out.len().is_multiple_of(16) {
        out.push(0);
    }
    if info_at_end {
        for (_, packed) in &blocks {
            out.extend_from_slice(packed);
        }
        out.extend_from_slice(&info_packed);
    } else {
        out.extend_from_slice(&info_packed);
        for (_, packed) in &blocks {
            out.extend_from_slice(packed);
        }
    }
    let total = out.len() as u64;
    out[size_at..size_at + 8].copy_from_slice(&total.to_be_bytes());
    out
}

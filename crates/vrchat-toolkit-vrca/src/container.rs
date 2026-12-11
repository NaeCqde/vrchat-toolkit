//! The container side of a rewrite: reading a bundle for its header, its block table and its
//! nodes, and writing one back from a data stream the caller has changed.
//!
//! Nothing here parses the SerializedFiles: [`open`] leaves them alone (the bundle is read with
//! `from_bytes_unparsed`), because the bytes of the stream — not the objects — are what a rewrite
//! touches.

use anyhow::Result;
use unity_asset_io::{Bundle, Compression, LzmaSettings, WriteOptions};

/// The dictionary size asked for when a block is written again instead of copied: the one Unity's
/// encoder uses for the bundles VRChat serves.
pub const DEFAULT_DICT_SIZE: u32 = 2 << 20;

/// The LZMA preset the bundles are packed with (0 fastest and biggest .. 9 slowest and smallest),
/// as [`crate::Options::lzma_preset`] defaults to it.
pub const DEFAULT_PRESET: u32 = 2;

/// How a bundle is written back: the compression, the block layout and the LZMA settings.
///
/// [`WriteOptions::like`] copies the source's block compression, its stream hash and its LZMA
/// dictionary; each caller here only says what the file it replaces said about the block layout.
fn options(
    bundle: &Bundle,
    block_size: usize,
    reuse_blocks: bool,
    inherit_lzma_dict: bool,
    preset: u32,
) -> WriteOptions {
    WriteOptions {
        compression: Compression::Lzma,
        block_size,
        reuse_blocks,
        inherit_lzma_dict,
        lzma: LzmaSettings::new(preset.min(9), DEFAULT_DICT_SIZE),
        ..WriteOptions::like(bundle)
    }
}

/// Parse a bundle for its container only: the header, the block table and the nodes.
pub fn open(bytes: &[u8]) -> Result<Bundle> {
    Bundle::from_bytes_unparsed(bytes)
}

/// The block layout of the source, re-encoding only the blocks whose contents changed (what
/// [`crate::rewrite`] writes by default).
pub fn kept(bundle: &Bundle, preset: u32) -> WriteOptions {
    options(
        bundle,
        WriteOptions::like(bundle).block_size,
        true,
        true,
        preset,
    )
}

/// The decompressed data stream: the nodes in stream order, with whatever gap was between them,
/// which is the bytes the block table describes. The ID of an avatar is looked for in it.
pub fn contents(bundle: &Bundle) -> Vec<u8> {
    let mut order: Vec<usize> = (0..bundle.nodes().len()).collect();
    order.sort_by_key(|&i| bundle.nodes()[i].offset);
    let mut out = Vec::with_capacity(bundle.nodes().iter().map(|n| n.size as usize).sum());
    for i in order {
        let node = &bundle.nodes()[i];
        // The gap in front of a node (the alignment between nodes) is part of the stream too.
        let gap = (node.offset as usize).saturating_sub(out.len());
        out.resize(out.len() + gap, 0);
        out.extend_from_slice(bundle.node_bytes(node).unwrap_or_default());
    }
    out
}

/// The container of a bundle whose data stream was rebuilt by the caller: the blocks of `stream`
/// (`block_size` 0 = the whole stream in one block), the block table compressed the way the source
/// had it, and `nodes` (offset, size, flags, path) in the order they are written.
pub fn assemble(
    bundle: &Bundle,
    nodes: &[(u64, u64, u32, String)],
    stream: &[u8],
    block_size: usize,
    preset: u32,
) -> Result<Vec<u8>> {
    let header = bundle.header();
    // The dictionary the source used, when it had one: the ratio Unity chose is what VRChat and the scan expect.
    let settings = LzmaSettings::new(
        preset.min(9),
        bundle.lzma_dict().unwrap_or(DEFAULT_DICT_SIZE),
    );
    let flags = (bundle.blocks().first().map_or(0, |b| u32::from(b.flags)) & !0x3f) | 1;
    let size = if block_size == 0 {
        stream.len().max(1)
    } else {
        block_size
    };
    let packed: Vec<Vec<u8>> = stream
        .chunks(size)
        .enumerate()
        .map(|(index, chunk)| match kept_block(bundle, index, chunk) {
            Some(bytes) => Ok(bytes.to_vec()),
            None => unity_asset_io::lzma::compress(chunk, settings),
        })
        .collect::<std::result::Result<_, _>>()?;

    // The block table: the stream hash, the blocks, then the nodes.
    let mut info = Vec::new();
    info.extend_from_slice(&bundle.stream_hash().unwrap_or([0; 16]));
    info.extend_from_slice(&(packed.len() as u32).to_be_bytes());
    for (chunk, bytes) in stream.chunks(size).zip(&packed) {
        info.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        info.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        info.extend_from_slice(&(flags as u16).to_be_bytes());
    }
    info.extend_from_slice(&(nodes.len() as u32).to_be_bytes());
    for (offset, size, node_flags, path) in nodes {
        info.extend_from_slice(&offset.to_be_bytes());
        info.extend_from_slice(&size.to_be_bytes());
        info.extend_from_slice(&node_flags.to_be_bytes());
        info.extend_from_slice(path.as_bytes());
        info.push(0);
    }

    // The block table keeps the compression it had. It has to actually be compressed: VRChat's scan fails a bundle
    // whose table is stored raw.
    let info_compression = Compression::from_flags(header.flags)?;
    let info_packed = match info_compression {
        Compression::None => info.clone(),
        Compression::Lzma => unity_asset_io::lzma::compress(&info, settings)?,
        Compression::Lz4 | Compression::Lz4Hc => lz4_flex::block::compress(&info),
    };
    if info_compression != Compression::None && info_packed.len() >= info.len() {
        anyhow::bail!("the block table did not shrink under compression");
    }

    let mut out =
        Vec::with_capacity(info_packed.len() + packed.iter().map(|b| b.len()).sum::<usize>() + 128);
    out.extend_from_slice(SIGNATURE);
    out.extend_from_slice(&header.version.to_be_bytes());
    out.extend_from_slice(header.unity_version.as_bytes());
    out.push(0);
    out.extend_from_slice(header.unity_revision.as_bytes());
    out.push(0);
    let size_pos = out.len();
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&(info_packed.len() as u32).to_be_bytes());
    out.extend_from_slice(&(info.len() as u32).to_be_bytes());
    out.extend_from_slice(&header.flags.to_be_bytes());
    if header.version >= 7 {
        align(&mut out);
    }
    // A bundle that keeps the block table at the end of the file (flag 0x80, which Unity 6 sets)
    // writes the blocks first and the table after them; the other way round everywhere else.
    if header.flags & FLAG_INFO_AT_END != 0 {
        for bytes in &packed {
            out.extend_from_slice(bytes);
        }
        if header.flags & FLAG_INFO_PADDING != 0 {
            align(&mut out);
        }
        out.extend_from_slice(&info_packed);
    } else {
        out.extend_from_slice(&info_packed);
        if header.flags & FLAG_INFO_PADDING != 0 {
            align(&mut out);
        }
        for bytes in &packed {
            out.extend_from_slice(bytes);
        }
    }
    let total = out.len() as u64;
    out[size_pos..size_pos + 8].copy_from_slice(&total.to_be_bytes());
    Ok(out)
}

/// The signature every UnityFS bundle starts with.
const SIGNATURE: &[u8] = b"UnityFS\0";

/// The block table is padded to 16 bytes when the bundle says so.
const FLAG_INFO_PADDING: u32 = 0x200;

/// The block table sits at the end of the file, after the blocks (what Unity 6 writes).
const FLAG_INFO_AT_END: u32 = 0x80;

/// The compressed bytes of block `index` as they were read, when that block still holds exactly
/// `chunk` and is still LZMA: writing it back as it came saves compressing a block nothing changed.
fn kept_block<'a>(bundle: &'a Bundle, index: usize, chunk: &[u8]) -> Option<&'a [u8]> {
    let block = bundle.blocks().get(index)?;
    if usize::try_from(block.uncompressed_size).ok()? != chunk.len() {
        return None;
    }
    match Compression::from_flags(u32::from(block.flags)) {
        Ok(Compression::Lzma) => {}
        _ => return None,
    }
    (bundle.block_bytes(index)? == chunk).then(|| bundle.packed_block(index))?
}

fn align(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(16) {
        out.push(0);
    }
}

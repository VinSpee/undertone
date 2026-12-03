// SPDX-License-Identifier: GPL-3.0-only
//! `.fwsc` packages as docs/pxpkg.js reads them: the identity, the image the pedal reads during an update, and the
//! checks of an official package (the way back) and of Gamut's own against its manifest, all before anything is sent to
//! a pedal. Each function answers what the JavaScript answers, byte for byte and word for word, on the recorded inputs of
//! protocol/tests/fixtures/record_midi.mjs (tests/midi.rs); the JavaScript is the specification.
use crate::crc::{crc16, enc};
use crate::uboot::{hex, sha256};

const BLOCKS: usize = 20;
const BLK: usize = 0x30;
const KEEP: usize = 0x2F;

/// The package identity ("PocketX_924"): one marker byte after each of the first 20 blocks.
pub fn product_of(fwsc: &[u8]) -> Result<String, String> {
    if fwsc.len() < BLOCKS * BLK {
        return Err("not a .fwsc package (too short)".into());
    }
    let mut s = String::new();
    for i in 0..BLOCKS {
        let m = fwsc[i * BLK + KEEP];
        if m != 0x7D {
            s.push(char::from(m.wrapping_sub(i as u8 + 1)));
        }
    }
    Ok(s)
}

/// The image the pedal addresses during an update: the package without its 20 marker bytes. `fwsc` is at least 20 blocks
/// long: `product_of` has accepted it.
pub fn logical_image(fwsc: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(fwsc.len().saturating_sub(BLOCKS));
    for i in 0..BLOCKS {
        out.extend_from_slice(&fwsc[i * BLK..i * BLK + KEEP]);
    }
    out.extend_from_slice(&fwsc[BLOCKS * BLK..]);
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&sha256(bytes))
}

/// One entry of a package's UFW list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: u16,
    pub name: String,
    pub off: usize,
    pub len: usize,
    pub crc_ok: bool,
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// JieLi UFW header (ENC 0xFFFF, CRC16): the entries of a package, or None when it is not a well-formed one.
pub fn ufw_entries(logical: &[u8]) -> Option<Vec<Entry>> {
    if logical.len() < 0x400 {
        return None;
    }
    let h = enc(&logical[..0x40], 0xFFFF);
    let n = le16(&h, 8) as usize;
    if crc16(&h[2..0x40], 0) != le16(&h, 0) || n == 0 || n > 11 {
        return None;
    }
    if crc16(&logical[0x40..0x40 + n * 0x50], 0) != le16(&h, 2) {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let e = enc(&logical[0x40 + i * 0x50..0x40 + (i + 1) * 0x50], 0xFFFF);
        let name = String::from_utf8_lossy(&e[0x40..]);
        let name = name.split('\0').next().unwrap_or_default().to_string();
        let (off, len) = (le32(&e, 8) as usize, le32(&e, 12) as usize);
        if off + len > logical.len() {
            return None;
        }
        out.push(Entry {
            kind: le16(&e, 0),
            name,
            off,
            len,
            crc_ok: crc16(&logical[off..off + len], 0) == le16(&e, 4),
        });
    }
    Some(out)
}

/// An official package this code has been checked against (M-VAVE / Donner downloads). The SHA-256 pins every byte; the
/// file name proves nothing.
pub struct Official {
    pub model: &'static str,
    pub product: &'static str,
    pub size: usize,
    pub sha256: &'static str,
}

pub const OFFICIAL: [Official; 3] = [
    Official {
        model: "PocketX",
        product: "PocketX_016",
        size: 692_244,
        sha256: "192a997f42ecb9ec0a136d4089f3d3b1fdc96b19f1d76fc237dca64f2119b5d9",
    },
    Official {
        model: "BlackBox",
        product: "BlackBox_020",
        size: 700_436,
        sha256: "c0fef191b860d3b20f77fc492a24986eef2d12df44bb5e38355684820e26cb08",
    },
    Official {
        model: "BlackBox",
        product: "BlackBox_021",
        size: 676_884,
        sha256: "1dc7bc50db2b8ac3468509a8c43eb871fead262ebe7727e28e4df882fad5bb87",
    },
];

/// The first official firmware, per model, whose flash head moved the app area from 0x4000 to 0x6000, behind a boot
/// loader that runs to 0x5CA0 (M-VAVE's BlackBox V22, then V23). The update loader of this project writes from 0x4000.
pub fn moved_head(model: &str) -> Option<u64> {
    (model == "BlackBox").then_some(22)
}

/// `Model_digits`, as the JavaScript's regular expressions read an identity: the model, and the digits' value.
fn model_and_number<'a>(product: &'a str, models: &[&str]) -> Option<(&'a str, &'a str)> {
    let (model, digits) = product.split_once('_')?;
    (models.contains(&model) && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some((model, digits))
}

/// An official package for the way back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub product: String,
    pub model: String,
    /// Its SHA-256 is one of `OFFICIAL`; otherwise it is at least a well-formed official package, and the person is asked.
    pub known: bool,
    pub image: Vec<u8>,
    pub sha256: String,
}

fn damaged(image: &[u8]) -> bool {
    let entries = ufw_entries(image);
    let find = |kind| entries.as_ref().and_then(|e| e.iter().find(|e| e.kind == kind));
    !matches!((find(0), find(100)), (Some(f), Some(o)) if f.crc_ok && o.crc_ok)
}

pub fn check_official(bytes: &[u8]) -> Result<Checked, String> {
    let product = product_of(bytes)?;
    let official =
        model_and_number(&product, &["PocketX", "BlackBox"]).filter(|(_, d)| d.parse::<u64>().is_ok_and(|n| n < 900));
    let Some((model, _)) = official else {
        return Err(format!(
            "not an official Pocket X / BlackBox package (identity \"{product}\")"
        ));
    };
    let sha = sha256_hex(bytes);
    let known = OFFICIAL
        .iter()
        .any(|k| k.size == bytes.len() && k.sha256 == sha && k.product == product);
    let image = logical_image(bytes);
    if !known && damaged(&image) {
        return Err("the package is damaged (UFW / CRC)".into());
    }
    Ok(Checked {
        model: model.to_string(),
        product,
        known,
        image,
        sha256: sha,
    })
}

/// A manifest entry of a Gamut package.
pub struct ManifestEntry<'a> {
    pub product: &'a str,
    pub size: usize,
    pub sha256: &'a str,
}

/// A Gamut package that has passed `verify_package`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub product: String,
    pub model: String,
    pub image: Vec<u8>,
}

/// An OpenPocket package against its manifest entry, before anything is sent to a pedal: size, SHA-256, identity
/// (`Model_9NN`) and the UFW structure.
pub fn verify_package(bytes: &[u8], entry: &ManifestEntry) -> Result<Verified, String> {
    if bytes.len() != entry.size {
        return Err(format!(
            "the package is {} bytes, the manifest says {}",
            bytes.len(),
            entry.size
        ));
    }
    let sha = sha256_hex(bytes);
    if sha != entry.sha256 {
        return Err(format!(
            "SHA-256 mismatch: the package is {sha}, the manifest says {}",
            entry.sha256
        ));
    }
    let product = product_of(bytes)?;
    let own = model_and_number(&product, &["PocketX", "BlackBox"])
        .filter(|(_, d)| d.len() == 3 && d.starts_with('9'))
        .map(|(m, _)| m);
    let Some(model) = own.filter(|_| product == entry.product) else {
        return Err(format!(
            "the package identity is \"{product}\", the manifest says {}",
            entry.product
        ));
    };
    let image = logical_image(bytes);
    if damaged(&image) {
        return Err("the package is damaged (UFW / CRC)".into());
    }
    Ok(Verified {
        model: model.to_string(),
        product,
        image,
    })
}

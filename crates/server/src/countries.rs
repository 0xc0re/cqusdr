//! Which country an address belongs to, from a file the owner makes with
//! `tools/countries.py` out of what the five registries publish.
//!
//! The file: `CQC1`, the day of the data as a number like 20260131, how many
//! IPv4 and how many IPv6 entries, then the starts of the IPv4 entries (32 bits
//! each), their countries (two letters each), the starts of the IPv6 entries (their
//! first 64 bits) and their countries. All numbers are little-endian. An entry
//! goes up to the next one. Two zeros instead of letters mean nobody knows.

use crate::files;
use anyhow::{Context, ensure};
use std::{collections::BTreeSet, fs, io::ErrorKind, net::IpAddr, path::Path};

const FILE: &str = "countries.bin";
const MAGIC: &[u8; 4] = b"CQC1";
const HEAD: usize = 16;
/// Several times what there is.
pub const MOST_BYTES: usize = 16 << 20;

pub type Code = [u8; 2];
const NOBODY: Code = [0, 0];

#[derive(Debug, Default, PartialEq)]
pub struct Countries {
    /// Such as 20260131.
    pub day: u32,
    v4: Vec<u32>,
    v4_codes: Vec<Code>,
    v6: Vec<u64>,
    v6_codes: Vec<Code>,
}

impl Countries {
    /// What the owner gave before, if anything.
    pub fn open(dir: &Path) -> anyhow::Result<Option<Self>> {
        let path = dir.join(FILE);
        let size = match fs::metadata(&path) {
            Ok(of) => of.len(),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        ensure!(size <= MOST_BYTES as u64, "{} is too big", path.display());
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        Self::read(&bytes).with_context(|| format!("mistake in {}", path.display())).map(Some)
    }

    pub fn save(dir: &Path, bytes: &[u8]) -> anyhow::Result<()> {
        files::replace(dir, FILE, bytes)
    }

    pub fn read(bytes: &[u8]) -> anyhow::Result<Self> {
        ensure!(bytes.len() >= HEAD && bytes.starts_with(MAGIC), "that file was not made by tools/countries.py");
        let number = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let (day, v4, v6) = (number(4), number(8) as u64, number(12) as u64);
        // Checked before anything is taken apart, so no count can ask for memory.
        ensure!(bytes.len() as u64 == HEAD as u64 + v4 * 6 + v6 * 10, "that file is not complete");
        ensure!(v4 + v6 > 0, "there are no addresses in that file");
        let (v4, v6) = (v4 as usize, v6 as usize);
        let (starts4, rest) = bytes[HEAD..].split_at(v4 * 4);
        let (codes4, rest) = rest.split_at(v4 * 2);
        let (starts6, codes6) = rest.split_at(v6 * 8);
        let codes = |bytes: &[u8]| bytes.as_chunks::<2>().0.to_vec();
        let all = Self {
            day,
            v4: starts4.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect(),
            v4_codes: codes(codes4),
            v6: starts6.as_chunks().0.iter().map(|b| u64::from_le_bytes(*b)).collect(),
            v6_codes: codes(codes6),
        };
        let in_order = all.v4.windows(2).all(|w| w[0] < w[1]) && all.v6.windows(2).all(|w| w[0] < w[1]);
        ensure!(in_order, "the addresses in that file are not in order");
        let good = |c: &Code| *c == NOBODY || c.iter().all(u8::is_ascii_uppercase);
        ensure!(all.v4_codes.iter().chain(&all.v6_codes).all(good), "the countries in that file make no sense");
        Ok(all)
    }

    /// Such as `US`. None when nobody knows.
    pub fn of(&self, ip: IpAddr) -> Option<String> {
        fn find<T: Ord>(starts: &[T], codes: &[Code], at: &T) -> Option<Code> {
            codes.get(starts.partition_point(|s| s <= at).checked_sub(1)?).copied()
        }
        let code = match ip.to_canonical() {
            IpAddr::V4(ip) => find(&self.v4, &self.v4_codes, &ip.to_bits()),
            IpAddr::V6(ip) => find(&self.v6, &self.v6_codes, &((ip.to_bits() >> 64) as u64)),
        };
        code.filter(|c| *c != NOBODY).map(name)
    }

    pub fn all(&self) -> BTreeSet<String> {
        let codes: BTreeSet<Code> = self.v4_codes.iter().chain(&self.v6_codes).copied().collect();
        codes.into_iter().filter(|c| *c != NOBODY).map(name).collect()
    }

    pub fn entries(&self) -> usize {
        self.v4.len() + self.v6.len()
    }
}

fn name(code: Code) -> String {
    code.map(char::from).iter().collect()
}

/// A file with these entries, for tests.
#[doc(hidden)]
pub fn pack(day: u32, v4: &[(u32, &str)], v6: &[(u64, &str)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for n in [day, v4.len() as u32, v6.len() as u32] {
        out.extend(n.to_le_bytes());
    }
    let code = |c: &str| <Code>::try_from(c.as_bytes()).unwrap_or(NOBODY);
    out.extend(v4.iter().flat_map(|(s, _)| s.to_le_bytes()));
    out.extend(v4.iter().flat_map(|(_, c)| code(c)));
    out.extend(v6.iter().flat_map(|(s, _)| s.to_le_bytes()));
    out.extend(v6.iter().flat_map(|(_, c)| code(c)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made_up() -> Vec<u8> {
        pack(
            20260131,
            &[(0xCB00_7100, "NZ"), (0xCB00_7180, ""), (0xCB00_71C0, "FR")],
            &[(0x2001_0DB8_0000_0000, "DE"), (0x2001_0DB9_0000_0000, "")],
        )
    }

    #[test]
    fn finds_the_country_of_both_kinds_of_address() {
        let all = Countries::read(&made_up()).expect("reads");
        let of = |ip: &str| all.of(ip.parse().expect("address"));
        assert_eq!(of("203.0.112.255"), None, "before the first");
        assert_eq!(of("203.0.113.0").as_deref(), Some("NZ"));
        assert_eq!(of("203.0.113.127").as_deref(), Some("NZ"));
        assert_eq!(of("203.0.113.128"), None);
        assert_eq!(of("255.255.255.255").as_deref(), Some("FR"));
        assert_eq!(of("::ffff:203.0.113.1").as_deref(), Some("NZ"));
        assert_eq!(of("2001:db8:ffff:ffff:ffff::1").as_deref(), Some("DE"));
        assert_eq!((of("2001:db9::1"), of("::1")), (None, None));
        assert_eq!(all.all().into_iter().collect::<Vec<_>>(), ["DE", "FR", "NZ"]);
    }

    #[test]
    fn damaged_files_are_refused_and_never_ask_for_memory() {
        let good = made_up();
        for length in 0..good.len() {
            assert!(Countries::read(&good[..length]).is_err(), "{length}");
        }
        let mut huge = good.clone();
        huge[8..16].fill(0xFF);
        assert!(Countries::read(&huge).is_err());
        assert!(Countries::read(&pack(1, &[(5, "NZ"), (5, "FR")], &[])).is_err(), "not in order");
        assert!(Countries::read(&pack(1, &[(5, "nz")], &[])).is_err());
        assert!(Countries::read(&pack(1, &[], &[])).is_err());
        assert!(Countries::read(b"<html>").is_err());
    }

    #[test]
    fn as_many_as_there_are_in_the_world_fit_and_are_found_quickly() {
        let v4: Vec<(u32, &str)> = (0..300_000).map(|n| (n * 14_000, if n % 2 == 0 { "NZ" } else { "FR" })).collect();
        let v6: Vec<(u64, &str)> = (0..300_000).map(|n| (n << 40, "DE")).collect();
        let bytes = pack(1, &v4, &v6);
        assert!(bytes.len() < MOST_BYTES / 3, "{}", bytes.len());
        let all = Countries::read(&bytes).expect("reads");
        assert_eq!(all.of(std::net::Ipv4Addr::from(14_000 * 7 + 5).into()).as_deref(), Some("FR"));
    }
}

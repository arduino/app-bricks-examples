// SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
//
// SPDX-License-Identifier: MPL-2.0

//! Filesystem access rooted at a configurable prefix, plus a few libc helpers.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Sys {
    root: PathBuf,
    /// With `--verbose`: the kinds of read errors already reported (shared by the clones).
    reported: Option<Arc<Mutex<HashSet<String>>>>,
}

impl Sys {
    pub fn new(root: &str) -> Self {
        Sys { root: PathBuf::from(root), reported: None }
    }

    /// Reports on stderr the files that exist but cannot be read (permissions, I/O errors).
    /// A missing file is normal (each board exposes different ones) and stays silent.
    /// Each kind of path is reported once: `proc/1234/fd` and `proc/99/fd` count as one.
    pub fn verbose(mut self) -> Self {
        self.reported = Some(Arc::new(Mutex::new(HashSet::new())));
        self
    }

    fn note(&self, path: &Path, err: &io::Error) {
        let Some(reported) = &self.reported else { return };
        if err.kind() == io::ErrorKind::NotFound {
            return;
        }
        if reported.lock().is_ok_and(|mut seen| seen.insert(path_kind(path))) {
            eprintln!("sysmon-collector: cannot read {}: {err}", path.display());
        }
    }

    pub fn is_real_root(&self) -> bool {
        self.root == Path::new("/")
    }

    pub fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel.trim_start_matches('/'))
    }

    pub fn read(&self, rel: &str) -> Option<String> {
        let path = self.p(rel);
        fs::read_to_string(&path).map_err(|e| self.note(&path, &e)).ok()
    }

    /// Reads a file into `buf` (cleared first), so a loop can reuse one allocation.
    pub fn read_into(&self, rel: &str, buf: &mut String) -> bool {
        buf.clear();
        let path = self.p(rel);
        fs::File::open(&path).and_then(|mut f| f.read_to_string(buf)).map_err(|e| self.note(&path, &e)).is_ok()
    }

    /// Reads a file, trimming whitespace and the NUL terminators of device-tree strings.
    pub fn read_trim(&self, rel: &str) -> Option<String> {
        let path = self.p(rel);
        let raw = fs::read(&path).map_err(|e| self.note(&path, &e)).ok()?;
        let s = String::from_utf8_lossy(&raw);
        let s = s.trim_matches(|c: char| c.is_whitespace() || c == '\0').replace('\0', " ");
        (!s.is_empty()).then_some(s)
    }

    pub fn read_num<T: FromStr>(&self, rel: &str) -> Option<T> {
        self.read_trim(rel)?.split_whitespace().next()?.parse().ok()
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.p(rel).exists()
    }

    pub fn read_dir(&self, rel: &str) -> Option<fs::ReadDir> {
        let path = self.p(rel);
        fs::read_dir(&path).map_err(|e| self.note(&path, &e)).ok()
    }

    /// Sorted entry names of a directory, empty when it cannot be read.
    pub fn list(&self, rel: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .read_dir(rel)
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort_by(|a, b| natural_cmp(a, b));
        names
    }

    /// Process ids found in /proc, ascending.
    pub fn pids(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = self
            .read_dir("proc")
            .map(|rd| rd.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect())
            .unwrap_or_default();
        pids.sort_unstable();
        pids
    }

    pub fn link_name(&self, rel: &str) -> Option<String> {
        let target = fs::read_link(self.p(rel)).ok()?;
        Some(target.file_name()?.to_string_lossy().into_owned())
    }

    pub fn detect_scope(&self) -> &'static str {
        if self.exists(".dockerenv") || self.exists("run/.containerenv") {
            "container"
        } else {
            "host"
        }
    }
}

/// The kind of a path, with every run of digits as one '#': "/proc/7/fd" and "/proc/1234/fd"
/// are the same kind.
fn path_kind(path: &Path) -> String {
    let mut kind = String::new();
    for c in path.to_string_lossy().chars() {
        if !c.is_ascii_digit() {
            kind.push(c);
        } else if !kind.ends_with('#') {
            kind.push('#');
        }
    }
    kind
}

/// Splits "thermal_zone12" into ("thermal_zone", 12).
fn natural_key(s: &str) -> (&str, u64) {
    let i = s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    (&s[..i], s[i..].parse::<u64>().unwrap_or(0))
}

/// Orders "thermal_zone2" before "thermal_zone10".
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    natural_key(a).cmp(&natural_key(b)).then_with(|| a.cmp(b))
}

pub fn read_f64(path: &Path) -> Option<f64> {
    fs::read_to_string(path).ok()?.split_whitespace().next()?.parse().ok()
}

#[cfg(unix)]
pub fn clk_tck() -> f64 {
    // SAFETY: sysconf has no preconditions.
    let v = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if v > 0 { v as f64 } else { 100.0 }
}

#[cfg(not(unix))]
pub fn clk_tck() -> f64 {
    100.0
}

#[cfg(unix)]
pub fn page_size() -> u64 {
    // SAFETY: sysconf has no preconditions.
    let v = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if v > 0 { v as u64 } else { 4096 }
}

#[cfg(not(unix))]
pub fn page_size() -> u64 {
    4096
}

/// (total, used, available) bytes of the filesystem holding `path`, like `df`.
#[cfg(unix)]
pub fn disk_usage(path: &str) -> Option<(u64, u64, u64)> {
    let c = std::ffi::CString::new(path).ok()?;
    // SAFETY: statvfs is a plain C struct of integers, for which all-zero bytes are a valid value.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `s` a valid, writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let frsize = s.f_frsize as u64;
    let total = s.f_blocks as u64 * frsize;
    let free = s.f_bfree as u64 * frsize;
    let avail = s.f_bavail as u64 * frsize;
    Some((total, total.saturating_sub(free), avail))
}

#[cfg(not(unix))]
pub fn disk_usage(_path: &str) -> Option<(u64, u64, u64)> {
    None
}

/// The id of the device holding `path` (st_dev): equal for bind mounts of one filesystem.
#[cfg(unix)]
pub fn device_id(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
pub fn device_id(_path: &Path) -> Option<u64> {
    None
}

/// Global IP addresses per interface (loopback and IPv6 link-local skipped).
#[cfg(unix)]
pub fn ip_addresses() -> Vec<(String, String)> {
    use std::ffi::CStr;
    use std::net::{Ipv4Addr, Ipv6Addr};

    let mut out = Vec::new();
    // SAFETY: getifaddrs allocates a linked list that is only read here, node by node, until
    // the null terminator, then released once with freeifaddrs. Names and addresses are
    // checked for null before use, and an address is cast to sockaddr_in / sockaddr_in6 only
    // after its family says it is one.
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
                continue;
            }
            let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
            if name == "lo" {
                continue;
            }
            match (*ifa.ifa_addr).sa_family as i32 {
                libc::AF_INET => {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    out.push((name, Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string()));
                }
                libc::AF_INET6 => {
                    let sin6 = &*(ifa.ifa_addr as *const libc::sockaddr_in6);
                    let ip = Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                    if !ip.is_loopback() && (ip.segments()[0] & 0xffc0) != 0xfe80 {
                        out.push((name, ip.to_string()));
                    }
                }
                _ => {}
            }
        }
        libc::freeifaddrs(ifap);
    }
    out
}

#[cfg(not(unix))]
pub fn ip_addresses() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("sysmon-sys-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["thermal_zone10", "thermal_zone2", "thermal_zone1", "cooling_device0", "thermal_zone"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["cooling_device0", "thermal_zone", "thermal_zone1", "thermal_zone2", "thermal_zone10"]);
        // A number too large for u64 does not panic.
        assert_eq!(natural_key("x99999999999999999999999"), ("x", 0));
    }

    #[test]
    fn reads_and_lists_under_the_root() {
        let root = temp_root("reads");
        fs::create_dir_all(root.join("proc/42/task")).unwrap();
        fs::create_dir_all(root.join("proc/7")).unwrap();
        fs::create_dir_all(root.join("proc/self")).unwrap();
        fs::write(root.join("proc/cpuinfo"), "x").unwrap();
        fs::write(root.join("model"), b"Arduino UNO Q\0\n").unwrap();
        fs::write(root.join("num"), "1804800 extra\n").unwrap();
        let sys = Sys::new(root.to_str().unwrap());

        assert_eq!(sys.pids(), vec![7, 42]);
        assert_eq!(sys.read_trim("model").as_deref(), Some("Arduino UNO Q"));
        assert_eq!(sys.read_num::<u64>("num"), Some(1804800));
        assert_eq!(sys.read_num::<u64>("missing"), None);
        assert_eq!(sys.read("/model").as_deref(), Some("Arduino UNO Q\0\n"));
        let mut buf = String::from("stale");
        assert!(sys.read_into("proc/cpuinfo", &mut buf));
        assert_eq!(buf, "x");
        assert!(!sys.read_into("proc/nope", &mut buf));
        assert!(buf.is_empty());
        assert_eq!(sys.list("proc"), ["7", "42", "cpuinfo", "self"]);
        assert!(sys.list("nope").is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scope_follows_the_container_marker() {
        let root = temp_root("scope");
        let sys = Sys::new(root.to_str().unwrap());
        assert_eq!(sys.detect_scope(), "host");
        fs::write(root.join(".dockerenv"), "").unwrap();
        assert_eq!(sys.detect_scope(), "container");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn verbose_ignores_missing_files() {
        let root = temp_root("verbose");
        let sys = Sys::new(root.to_str().unwrap()).verbose();
        // Must not panic nor report: a missing file is the normal case.
        assert_eq!(sys.read("nope"), None);
        assert!(sys.reported.as_ref().unwrap().lock().unwrap().is_empty());
        // A directory read as a file is a real error, reported once per kind of path.
        fs::create_dir_all(root.join("a1")).unwrap();
        fs::create_dir_all(root.join("a22")).unwrap();
        assert_eq!(sys.read("a1"), None);
        assert_eq!(sys.read("a22"), None);
        assert_eq!(sys.reported.as_ref().unwrap().lock().unwrap().len(), 1);
        // Another kind of path is reported on its own.
        fs::create_dir_all(root.join("b")).unwrap();
        assert_eq!(sys.read("b"), None);
        assert_eq!(sys.reported.as_ref().unwrap().lock().unwrap().len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn path_kinds() {
        assert_eq!(path_kind(Path::new("/proc/7/fd")), "/proc/#/fd");
        assert_eq!(path_kind(Path::new("/proc/1234/fd")), "/proc/#/fd");
        assert_eq!(path_kind(Path::new("/sys/devices/system/cpu/cpu10/cpufreq")), "/sys/devices/system/cpu/cpu#/cpufreq");
        assert_eq!(path_kind(Path::new("/proc/1/task/2")), "/proc/#/task/#");
    }

    #[cfg(unix)]
    #[test]
    fn disk_usage_of_root() {
        let (total, used, avail) = disk_usage("/").unwrap();
        assert!(total > 0 && used <= total && avail <= total);
        assert_eq!(disk_usage("/definitely/not/here"), None);
        assert!(clk_tck() >= 1.0);
        assert!(page_size().is_power_of_two());
    }
}

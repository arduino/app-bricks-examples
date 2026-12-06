// SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
//
// SPDX-License-Identifier: MPL-2.0

//! Periodic sampling. Rates (CPU %, bytes/s, process CPU) are computed between two calls.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::accel::{self, classify_fd, Device, Freq, Kind};
use crate::info::is_cpu_dir;
use crate::model::{
    Accel, AccelUser, Core, Cpu, Disk, DiskIo, DiskUsage, Iface, Mem, Metrics, Net, Procs, Temps, TopProc, Wifi, Zone,
};
use crate::parse::{self, CpuTimes};
use crate::sys::{self, Sys};

const SECTOR: u64 = 512;

/// Cumulated engine time (ns) is tracked per (kind, driver, DRM client id, engine).
type DrmKey = (Kind, String, String, String);

pub struct Collector {
    sys: Sys,
    top: usize,
    clk_tck: f64,
    page_size: u64,
    scope: &'static str,
    gpu: Device,
    npu: Device,
    prev_at: Option<Instant>,
    prev_cpu: Option<CpuTimes>,
    prev_cores: HashMap<usize, CpuTimes>,
    prev_net: HashMap<String, (u64, u64)>,
    prev_disk: HashMap<String, (u64, u64)>,
    prev_procs: HashMap<u32, u64>,
    prev_drm: HashMap<DrmKey, u64>,
    /// Values that never change once read, so they are read once: a thermal zone's type and a
    /// core's maximum frequency. A failed read is not cached and is retried.
    zone_names: HashMap<String, String>,
    core_max_mhz: HashMap<usize, f64>,
}

/// What one pass over /proc found.
struct Scan {
    procs: Procs,
    users: Vec<AccelUser>,
    /// Accelerator busy % derived from the DRM fdinfo statistics.
    drm_busy: HashMap<Kind, f64>,
}

fn rate(cur: u64, prev: Option<u64>, dt: Option<f64>) -> Option<f64> {
    let dt = dt?;
    Some(cur.checked_sub(prev?)? as f64 / dt)
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn max_of(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |a| a.max(v))))
}

/// Whole disks only: partitions, loop, ram and zram devices are skipped.
pub fn is_whole_disk(name: &str) -> bool {
    let digits_after = |p: &str| name.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()));
    if digits_after("mmcblk") {
        return true;
    }
    if let Some(r) = name.strip_prefix("nvme") {
        // nvme0n1 but not nvme0n1p1
        return r.contains('n') && !r.contains('p');
    }
    ["sd", "vd", "hd"].iter().any(|p| name.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase())))
}

/// A cpufreq value of one core in MHz, from a file in kHz.
fn core_mhz(sys: &Sys, id: usize, file: &str) -> Option<f64> {
    sys.read_num::<f64>(&format!("sys/devices/system/cpu/cpu{id}/cpufreq/{file}")).map(|khz| (khz / 1000.0).round())
}

impl Collector {
    pub fn new(sys: Sys, top: usize) -> Self {
        Collector {
            gpu: accel::detect_gpu(&sys),
            npu: accel::detect_npu(&sys),
            scope: sys.detect_scope(),
            sys,
            top,
            clk_tck: sys::clk_tck(),
            page_size: sys::page_size(),
            prev_at: None,
            prev_cpu: None,
            prev_cores: HashMap::new(),
            prev_net: HashMap::new(),
            prev_disk: HashMap::new(),
            prev_procs: HashMap::new(),
            prev_drm: HashMap::new(),
            zone_names: HashMap::new(),
            core_max_mhz: HashMap::new(),
        }
    }

    pub fn sample(&mut self, ts_ms: u64) -> Metrics {
        self.sample_at(ts_ms, Instant::now())
    }

    /// Same as `sample` with an injected clock, so tests get deterministic rates.
    pub fn sample_at(&mut self, ts_ms: u64, now: Instant) -> Metrics {
        let dt = self.prev_at.map(|p| now.duration_since(p).as_secs_f64()).filter(|d| *d > 0.0);
        self.prev_at = Some(now);

        let cpu = self.cpu();
        let scan = self.processes(dt);
        Metrics {
            ts: ts_ms,
            scope: self.scope,
            uptime_s: self.sys.read("proc/uptime").and_then(|u| u.split_whitespace().next()?.parse::<f64>().ok()),
            cpu,
            load: self.sys.read("proc/loadavg").as_deref().and_then(parse::parse_loadavg),
            mem: self.mem(),
            temps: self.temps(),
            net: self.net(dt),
            wifi: self.wifi(),
            disk: Disk { io: self.disk_io(dt), usage: self.disk_usage() },
            gpu: self.accel_value(Kind::Gpu, scan.drm_busy.get(&Kind::Gpu).copied(), &scan.users),
            npu: self.accel_value(Kind::Npu, scan.drm_busy.get(&Kind::Npu).copied(), &scan.users),
            procs: scan.procs,
        }
    }

    fn cpu(&mut self) -> Cpu {
        let (total, cores) = parse::parse_proc_stat(&self.sys.read("proc/stat").unwrap_or_default());
        let (usage, iowait) = match (total, self.prev_cpu) {
            (Some(t), Some(p)) => t.usage_since(&p).map_or((None, None), |(u, io)| (Some(round1(u)), Some(round1(io)))),
            _ => (None, None),
        };
        if let Some(t) = total {
            self.prev_cpu = Some(t);
        }
        let mut per_core = Vec::with_capacity(cores.len());
        for (id, t) in &cores {
            let usage = self.prev_cores.get(id).and_then(|p| t.usage_since(p)).map(|(u, _)| round1(u));
            let max_mhz = match self.core_max_mhz.get(id) {
                Some(m) => Some(*m),
                None => {
                    let m = core_mhz(&self.sys, *id, "cpuinfo_max_freq");
                    if let Some(v) = m {
                        self.core_max_mhz.insert(*id, v);
                    }
                    m
                }
            };
            per_core.push(Core { id: *id, usage, mhz: core_mhz(&self.sys, *id, "scaling_cur_freq"), max_mhz });
        }
        self.prev_cores = cores.into_iter().collect();
        let online = self
            .sys
            .read_dir("sys/devices/system/cpu")
            .map(|rd| rd.flatten().filter(|e| is_cpu_dir(&e.file_name().to_string_lossy())).count())
            .unwrap_or(0);
        let freqs: Vec<f64> = per_core.iter().filter_map(|c| c.mhz).collect();
        Cpu {
            usage,
            iowait,
            count: online.max(freqs.len()),
            freq_avg_mhz: (!freqs.is_empty()).then(|| (freqs.iter().sum::<f64>() / freqs.len() as f64).round()),
            freq_max_mhz: max_of(freqs.iter().copied()),
            cores: per_core,
        }
    }

    fn mem(&self) -> Mem {
        let m = parse::parse_meminfo(&self.sys.read("proc/meminfo").unwrap_or_default());
        let g = |k: &str| m.get(k).copied().unwrap_or(0);
        let total = g("MemTotal");
        let available = m.get("MemAvailable").copied().unwrap_or_else(|| g("MemFree") + g("Buffers") + g("Cached"));
        let used = total.saturating_sub(available);
        let swap_total = g("SwapTotal");
        let swap_used = swap_total.saturating_sub(g("SwapFree"));
        let pct = |a: u64, b: u64| (b > 0).then(|| round1(a as f64 / b as f64 * 100.0));
        Mem {
            total,
            used,
            available,
            free: g("MemFree"),
            cached: g("Cached") + g("SReclaimable"),
            buffers: g("Buffers"),
            shared: g("Shmem"),
            percent: pct(used, total),
            swap_total,
            swap_used,
            swap_percent: pct(swap_used, swap_total),
            zram: self.sys.read_dir("sys/block").is_some_and(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("zram"))),
        }
    }

    fn temps(&mut self) -> Temps {
        let mut zones = Vec::new();
        for z in self.sys.list("sys/class/thermal") {
            if !z.starts_with("thermal_zone") {
                continue;
            }
            let base = format!("sys/class/thermal/{z}");
            let Some(raw) = self.sys.read_num::<f64>(&format!("{base}/temp")) else { continue };
            // Thermal zones always report millidegrees Celsius.
            let c = raw / 1000.0;
            if !(-40.0..=150.0).contains(&c) || c == 0.0 {
                continue;
            }
            let name = match self.zone_names.get(&z) {
                Some(name) => name.clone(),
                None => match self.sys.read_trim(&format!("{base}/type")) {
                    Some(name) => {
                        self.zone_names.insert(z, name.clone());
                        name
                    }
                    None => z,
                },
            };
            zones.push(Zone { name, c: round1(c) });
        }
        Temps { max: max_of(zones.iter().map(|z| z.c)), zones }
    }

    fn net(&mut self, dt: Option<f64>) -> Net {
        let mut ifaces = Vec::new();
        let mut next = HashMap::new();
        let (mut rx_sum, mut tx_sum, mut any) = (0.0, 0.0, false);
        for (iface, rx, tx) in parse::parse_net_dev(&self.sys.read("proc/net/dev").unwrap_or_default()) {
            if iface == "lo" {
                continue;
            }
            let prev = self.prev_net.get(&iface).copied();
            let rx_bps = rate(rx, prev.map(|p| p.0), dt);
            let tx_bps = rate(tx, prev.map(|p| p.1), dt);
            if let (Some(r), Some(t)) = (rx_bps, tx_bps) {
                rx_sum += r;
                tx_sum += t;
                any = true;
            }
            let state = self.sys.read_trim(&format!("sys/class/net/{iface}/operstate"));
            ifaces.push(Iface {
                iface: iface.clone(),
                rx_bps: rx_bps.map(f64::round),
                tx_bps: tx_bps.map(f64::round),
                rx_total: rx,
                tx_total: tx,
                state,
            });
            next.insert(iface, (rx, tx));
        }
        self.prev_net = next;
        Net { ifaces, rx_bps: any.then_some(rx_sum.round()), tx_bps: any.then_some(tx_sum.round()) }
    }

    fn wifi(&self) -> Vec<Wifi> {
        parse::parse_wireless(&self.sys.read("proc/net/wireless").unwrap_or_default())
            .into_iter()
            .map(|(iface, quality, signal_dbm)| Wifi { iface, quality, signal_dbm })
            .collect()
    }

    fn disk_io(&mut self, dt: Option<f64>) -> Vec<DiskIo> {
        let mut out = Vec::new();
        let mut next = HashMap::new();
        for (dev, rd, wr) in parse::parse_diskstats(&self.sys.read("proc/diskstats").unwrap_or_default()) {
            if !is_whole_disk(&dev) {
                continue;
            }
            let prev = self.prev_disk.get(&dev).copied();
            out.push(DiskIo {
                dev: dev.clone(),
                read_bps: rate(rd * SECTOR, prev.map(|p| p.0 * SECTOR), dt).map(f64::round),
                write_bps: rate(wr * SECTOR, prev.map(|p| p.1 * SECTOR), dt).map(f64::round),
                read_total: rd * SECTOR,
                write_total: wr * SECTOR,
            });
            next.insert(dev, (rd, wr));
        }
        self.prev_disk = next;
        out
    }

    fn disk_usage(&self) -> Vec<DiskUsage> {
        let mut points = vec![("/".to_string(), String::new(), String::new())];
        for line in self.sys.read("proc/self/mounts").unwrap_or_default().lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 3 || !f[0].starts_with("/dev/") || f[0].starts_with("/dev/loop") || f[2] == "squashfs" {
                continue;
            }
            points.push((f[1].replace("\\040", " "), f[0].to_string(), f[2].to_string()));
        }
        let (mut seen_mounts, mut seen_devs) = (HashSet::new(), HashSet::new());
        let mut out = Vec::new();
        for (mount, source, fstype) in points {
            let path = self.sys.p(&mount);
            // Files bind-mounted by the container runtime (/etc/hosts...) are not storage.
            if !path.is_dir() || !seen_mounts.insert(mount.clone()) {
                continue;
            }
            // Bind mounts of one filesystem share its device id: list it once.
            if sys::device_id(&path).is_some_and(|dev| !seen_devs.insert(dev)) {
                continue;
            }
            let Some((total, used, available)) = path.to_str().and_then(sys::disk_usage) else { continue };
            if total == 0 {
                continue;
            }
            out.push(DiskUsage {
                mount,
                source: (!source.is_empty()).then_some(source),
                fstype: (!fstype.is_empty()).then_some(fstype),
                total,
                used,
                available,
                percent: round1(used as f64 / (used + available).max(1) as f64 * 100.0),
            });
        }
        out
    }

    /// The name of a process: /proc/<pid>/comm, or the one of its stat line if it just exited.
    fn comm_of(&self, pid: u32, fallback: String) -> String {
        self.sys.read_trim(&format!("proc/{pid}/comm")).unwrap_or(fallback)
    }

    /// One pass over /proc: process count, top by CPU, accelerator users and DRM busy %.
    fn processes(&mut self, dt: Option<f64>) -> Scan {
        struct Row {
            pid: u32,
            comm: String,
            cpu: Option<f64>,
            rss: u64,
        }
        let mut rows = Vec::new();
        let mut next = HashMap::new();
        let mut holders: Vec<(u32, String, Kind)> = Vec::new();
        let mut drm_now: HashMap<DrmKey, u64> = HashMap::new();
        let (mut count, mut threads) = (0usize, 0u64);
        // Reused for every process: no allocation per file read.
        let (mut stat, mut fdinfo) = (String::new(), String::new());

        for pid in self.sys.pids() {
            if !self.sys.read_into(&format!("proc/{pid}/stat"), &mut stat) {
                continue;
            }
            let Some(st) = parse::parse_pid_stat(&stat) else { continue };
            count += 1;
            threads += st.threads;
            let cpu = match (self.prev_procs.get(&pid), dt) {
                (Some(prev), Some(dt)) => Some(round1(st.ticks.saturating_sub(*prev) as f64 / self.clk_tck / dt * 100.0)),
                _ => None,
            };
            next.insert(pid, st.ticks);

            let mut held = [false; 2];
            if let Some(fds) = self.sys.read_dir(&format!("proc/{pid}/fd")) {
                for fd in fds.flatten() {
                    let Ok(target) = std::fs::read_link(fd.path()) else { continue };
                    let Some((kind, has_stats)) = classify_fd(&target.to_string_lossy()) else { continue };
                    held[kind as usize] = true;
                    if !has_stats {
                        continue;
                    }
                    if !self.sys.read_into(&format!("proc/{pid}/fdinfo/{}", fd.file_name().to_string_lossy()), &mut fdinfo) {
                        continue;
                    }
                    let Some(info) = parse::parse_fdinfo(&fdinfo) else { continue };
                    for (engine, ns) in info.engines {
                        // Several fds may share one DRM client: keep it once.
                        drm_now.insert((kind, info.driver.clone(), info.client_id.clone(), engine), ns);
                    }
                }
            }
            for kind in [Kind::Gpu, Kind::Npu] {
                if held[kind as usize] {
                    holders.push((pid, st.comm.clone(), kind));
                }
            }
            rows.push(Row { pid, comm: st.comm, cpu, rss: st.rss_pages * self.page_size });
        }
        self.prev_procs = next;

        let mut drm_busy: HashMap<Kind, f64> = HashMap::new();
        if let Some(dt) = dt {
            let mut per_engine: HashMap<(Kind, String, String), u64> = HashMap::new();
            for (key, ns) in &drm_now {
                if let Some(prev) = self.prev_drm.get(key) {
                    *per_engine.entry((key.0, key.1.clone(), key.3.clone())).or_default() += ns.saturating_sub(*prev);
                }
            }
            for ((kind, _, _), ns) in per_engine {
                let pct = (ns as f64 / (dt * 1e9) * 100.0).clamp(0.0, 100.0);
                let e = drm_busy.entry(kind).or_insert(0.0);
                *e = e.max(round1(pct));
            }
        }
        self.prev_drm = drm_now;

        rows.sort_by(|a, b| b.cpu.unwrap_or(0.0).total_cmp(&a.cpu.unwrap_or(0.0)).then(b.rss.cmp(&a.rss)));
        // The name file is read only for the few rows that are shown.
        let top = rows
            .into_iter()
            .take(self.top)
            .map(|r| TopProc { name: self.comm_of(r.pid, r.comm), pid: r.pid, cpu: r.cpu, rss: r.rss })
            .collect();
        let users = holders.into_iter().map(|(pid, comm, kind)| AccelUser { name: self.comm_of(pid, comm), pid, kind }).collect();
        Scan { procs: Procs { count, threads, top }, users, drm_busy }
    }

    fn accel_value(&self, kind: Kind, drm_busy: Option<f64>, users: &[AccelUser]) -> Accel {
        let d = match kind {
            Kind::Gpu => &self.gpu,
            Kind::Npu => &self.npu,
        };
        let users: Vec<AccelUser> = users.iter().filter(|u| u.kind == kind).cloned().collect();
        let (busy, busy_source) = match d.read_busy() {
            Some(b) => (Some(round1(b)), Some("sysfs")),
            None => (drm_busy, drm_busy.map(|_| "fdinfo")),
        };
        Accel {
            present: d.present || !users.is_empty(),
            name: d.name.clone(),
            busy,
            busy_source,
            freq_mhz: d.freq.as_ref().and_then(Freq::cur_mhz).map(f64::round),
            freq_max_mhz: d.freq.as_ref().and_then(Freq::max_mhz).map(f64::round),
            state: d.state(&self.sys),
            users,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_disks() {
        for d in ["mmcblk0", "nvme0n1", "sda", "vdb"] {
            assert!(is_whole_disk(d), "{d}");
        }
        for d in ["mmcblk0p1", "mmcblk0boot0", "nvme0n1p2", "sda1", "loop0", "zram0", "ram0", "dm-0"] {
            assert!(!is_whole_disk(d), "{d}");
        }
    }

    #[test]
    fn rates() {
        assert_eq!(rate(300, Some(100), Some(2.0)), Some(100.0));
        assert_eq!(rate(100, Some(300), Some(2.0)), None);
        assert_eq!(rate(100, None, Some(2.0)), None);
        assert_eq!(rate(300, Some(100), None), None);
    }

    #[test]
    fn rounding_and_maximum() {
        assert_eq!(round1(12.34), 12.3);
        assert_eq!(round1(12.36), 12.4);
        assert_eq!(max_of([1.0, 7.5, 3.0].into_iter()), Some(7.5));
        assert_eq!(max_of(std::iter::empty()), None);
    }
}

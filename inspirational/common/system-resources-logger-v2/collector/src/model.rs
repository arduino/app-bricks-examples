// SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
//
// SPDX-License-Identifier: MPL-2.0

//! The JSON printed by the collector, as types.
//!
//! This is the contract with `python/main.py` (the `MEASURES` table reads `cpu.usage`,
//! `mem.percent`, `temps.max`…) and with `assets/app.js`. Renaming or removing a field here
//! breaks them, and `fixture_tests::golden_uno_q` fails until the golden file is reviewed.
//! `Option` fields are always present and serialize to `null` when the value is unknown.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::accel::Kind;

// ---- one sample ({"metrics": ...}) ----

#[derive(Serialize)]
pub struct Metrics {
    pub ts: u64,
    pub scope: &'static str,
    pub uptime_s: Option<f64>,
    pub cpu: Cpu,
    pub load: Option<[f64; 3]>,
    pub mem: Mem,
    pub temps: Temps,
    pub net: Net,
    pub wifi: Vec<Wifi>,
    pub disk: Disk,
    pub gpu: Accel,
    pub npu: Accel,
    pub procs: Procs,
}

#[derive(Serialize)]
pub struct Cpu {
    pub usage: Option<f64>,
    pub iowait: Option<f64>,
    pub cores: Vec<Core>,
    pub count: usize,
    pub freq_avg_mhz: Option<f64>,
    pub freq_max_mhz: Option<f64>,
}

#[derive(Serialize)]
pub struct Core {
    pub id: usize,
    pub usage: Option<f64>,
    pub mhz: Option<f64>,
    pub max_mhz: Option<f64>,
}

#[derive(Serialize)]
pub struct Mem {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub free: u64,
    pub cached: u64,
    pub buffers: u64,
    pub shared: u64,
    pub percent: Option<f64>,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_percent: Option<f64>,
    pub zram: bool,
}

#[derive(Serialize)]
pub struct Temps {
    pub zones: Vec<Zone>,
    pub max: Option<f64>,
}

#[derive(Serialize)]
pub struct Zone {
    pub name: String,
    pub c: f64,
}

#[derive(Serialize)]
pub struct Net {
    pub ifaces: Vec<Iface>,
    pub rx_bps: Option<f64>,
    pub tx_bps: Option<f64>,
}

#[derive(Serialize)]
pub struct Iface {
    pub iface: String,
    pub rx_bps: Option<f64>,
    pub tx_bps: Option<f64>,
    pub rx_total: u64,
    pub tx_total: u64,
    pub state: Option<String>,
}

#[derive(Serialize)]
pub struct Wifi {
    pub iface: String,
    pub quality: f64,
    pub signal_dbm: f64,
}

#[derive(Serialize)]
pub struct Disk {
    pub io: Vec<DiskIo>,
    pub usage: Vec<DiskUsage>,
}

#[derive(Serialize)]
pub struct DiskIo {
    pub dev: String,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub read_total: u64,
    pub write_total: u64,
}

#[derive(Serialize)]
pub struct DiskUsage {
    pub mount: String,
    pub source: Option<String>,
    pub fstype: Option<String>,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub percent: f64,
}

/// GPU or NPU. `busy_source` is "sysfs" or "fdinfo" (derived from the DRM usage stats).
#[derive(Serialize)]
pub struct Accel {
    pub present: bool,
    pub name: Option<String>,
    pub busy: Option<f64>,
    pub busy_source: Option<&'static str>,
    pub freq_mhz: Option<f64>,
    pub freq_max_mhz: Option<f64>,
    pub state: Option<String>,
    pub users: Vec<AccelUser>,
}

#[derive(Clone, Serialize)]
pub struct AccelUser {
    pub pid: u32,
    pub name: String,
    pub kind: Kind,
}

#[derive(Serialize)]
pub struct Procs {
    pub count: usize,
    pub threads: u64,
    pub top: Vec<TopProc>,
}

#[derive(Serialize)]
pub struct TopProc {
    pub pid: u32,
    pub name: String,
    pub cpu: Option<f64>,
    pub rss: u64,
}

// ---- static description ({"info": ...}) ----

#[derive(Serialize)]
pub struct Info {
    pub board: Board,
    pub cpu: CpuInfo,
    pub kernel: Kernel,
    pub os: Os,
    pub firmware: Vec<Fw>,
    pub network: Network,
    pub scope: &'static str,
    pub collector: &'static str,
}

#[derive(Serialize)]
pub struct Board {
    pub model: Option<String>,
    /// "UNO Q", "VENTUNO Q" or null for another board.
    pub family: Option<&'static str>,
    pub compatible: Option<String>,
    pub soc: Option<String>,
    pub soc_family: Option<String>,
    pub soc_id: Option<String>,
    pub soc_revision: Option<String>,
    pub soc_vendor: Option<String>,
    pub serial: Option<String>,
    pub hostname: Option<String>,
}

#[derive(Serialize)]
pub struct CpuInfo {
    pub types: Vec<CpuType>,
    pub count: usize,
    pub max_mhz: Option<f64>,
    pub governor: Option<String>,
}

#[derive(Serialize)]
pub struct CpuType {
    pub name: String,
    pub count: usize,
}

#[derive(Serialize)]
pub struct Kernel {
    pub release: Option<String>,
    pub version: Option<String>,
    pub arch: String,
    pub compiler: Option<String>,
    pub cmdline: Option<String>,
    pub boot_params: BTreeMap<String, String>,
    pub modules: Option<usize>,
    pub tainted: Option<u64>,
    /// "PREEMPT", "PREEMPT_RT" or null.
    pub preempt: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Os {
    pub name: Option<String>,
    pub id: Option<String>,
    pub version: Option<String>,
    pub build: Option<String>,
    /// Inside the App Lab container this is the Python image, not the board's distribution.
    pub is_container_image: bool,
}

/// One firmware line. `kind` is a stable key (uefi, ec, boot, soc_image, coprocessor, wifi,
/// ethernet, storage, gpu) that the dashboard translates; the other fields are raw values.
#[derive(Default, Serialize)]
pub struct Fw {
    pub kind: &'static str,
    pub name: Option<String>,
    pub version: Option<String>,
    pub detail: Option<String>,
    pub state: Option<String>,
    pub driver: Option<String>,
    pub source: &'static str,
}

impl Fw {
    pub fn new(kind: &'static str, source: &'static str) -> Self {
        Fw { kind, source, ..Default::default() }
    }

    /// A line with no version, detail, state or driver tells nothing: it is dropped.
    pub fn keep(self) -> Option<Fw> {
        let empty = self.version.is_none() && self.detail.is_none() && self.state.is_none() && self.driver.is_none();
        (!empty).then_some(self)
    }
}

#[derive(Serialize)]
pub struct Network {
    pub addresses: BTreeMap<String, Vec<String>>,
    pub mac: BTreeMap<String, String>,
}

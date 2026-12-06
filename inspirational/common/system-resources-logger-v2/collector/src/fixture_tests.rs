// SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
//
// SPDX-License-Identifier: MPL-2.0

//! End-to-end checks against fake /proc + /sys trees shaped like the Arduino boards.
//!
//! `golden_uno_q` freezes the whole JSON the dashboard and `main.py` read. When the schema
//! changes on purpose, regenerate it with `UPDATE_GOLDEN=1 cargo test` and review the diff.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::{info, metrics::Collector, sys::Sys};

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn mkdir(root: &Path, rel: &str) {
    fs::create_dir_all(root.join(rel)).unwrap();
}

/// A fresh fake root, unique per test (tests of one binary run in parallel threads).
fn fresh_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sysmon-fixture-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

fn remove_path(v: &mut Value, path: &[&str]) {
    let (last, parents) = path.split_last().unwrap();
    let mut cur = v;
    for key in parents {
        cur = &mut cur[*key];
    }
    if let Some(map) = cur.as_object_mut() {
        map.remove(*last);
    }
}

/// The golden text is embedded at build time, so the test binary does not depend on where the
/// sources are at run time (it can be cross-built and run elsewhere).
const UNO_Q_GOLDEN: &str = include_str!("golden/uno_q.json");

fn assert_golden(name: &str, golden: &str, actual: &Value) {
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("golden").join(name);
        fs::write(&path, serde_json::to_string_pretty(actual).unwrap() + "\n").unwrap();
        return;
    }
    let expected: Value = serde_json::from_str(golden).unwrap();
    assert_eq!(&expected, actual, "output differs from src/golden/{name}: review it, then UPDATE_GOLDEN=1 cargo test");
}

fn fake_uno_q(tag: &str) -> PathBuf {
    let root = fresh_root(tag);
    write(&root, "sys/firmware/devicetree/base/model", "Arduino UNO Q\0");
    write(&root, "sys/devices/soc0/machine", "QRB2210\n");
    write(&root, "sys/devices/soc0/revision", "1.0\n");
    write(&root, "proc/sys/kernel/osrelease", "6.16.7-arduino\n");
    write(&root, "proc/sys/kernel/version", "#1 SMP PREEMPT Tue Oct  7 10:00:00 UTC 2025\n");
    write(&root, "proc/version", "Linux version 6.16.7-arduino (b@h) (aarch64-linux-gnu-gcc (GCC) 14.2.0, GNU ld 2.44) #1 SMP PREEMPT\n");
    write(&root, "proc/cmdline", "root=/dev/mmcblk0p68 androidboot.bootloader=UEFI-2.1\n");
    write(&root, "proc/cpuinfo", "processor\t: 0\nCPU implementer\t: 0x41\nCPU part\t: 0xd03\n\nprocessor\t: 1\nCPU implementer\t: 0x41\nCPU part\t: 0xd03\n");
    write(&root, "proc/stat", "cpu  100 0 100 800 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\n");
    write(&root, "proc/meminfo", "MemTotal: 2000 kB\nMemFree: 500 kB\nMemAvailable: 1000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
    write(&root, "proc/loadavg", "0.50 0.40 0.30 1/100 1234\n");
    write(&root, "sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "1804800\n");
    write(&root, "sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "2016000\n");
    write(&root, "sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "1209600\n");
    write(&root, "sys/class/thermal/thermal_zone0/type", "cpuss-0-thermal\n");
    write(&root, "sys/class/thermal/thermal_zone0/temp", "48500\n");
    write(&root, "sys/class/thermal/thermal_zone1/type", "gpu-thermal\n");
    write(&root, "sys/class/thermal/thermal_zone1/temp", "51200\n");
    write(&root, "sys/class/kgsl/kgsl-3d0/gpu_model", "Adreno702v1\n");
    write(&root, "sys/class/kgsl/kgsl-3d0/gpu_busy_percentage", "37 %\n");
    write(&root, "sys/class/kgsl/kgsl-3d0/devfreq/cur_freq", "845000000\n");
    write(&root, "sys/class/kgsl/kgsl-3d0/devfreq/max_freq", "1123000000\n");
    write(&root, "sys/class/remoteproc/remoteproc0/name", "cdsp\n");
    write(&root, "sys/class/remoteproc/remoteproc0/firmware", "qcom/qcm2290/cdsp.mbn\n");
    write(&root, "sys/class/remoteproc/remoteproc0/state", "running\n");
    write(&root, "sys/bus/mmc/devices/mmc0-0001/type", "MMC\n");
    write(&root, "sys/bus/mmc/devices/mmc0-0001/name", "DG4016\n");
    write(&root, "sys/bus/mmc/devices/mmc0-0001/fwrev", "0x0300000000000000\n");
    root
}

#[test]
fn uno_q_fixture() {
    let root = fake_uno_q("uno");
    let sys = Sys::new(root.to_str().unwrap());

    let i = to_json(&info::collect(&sys));
    assert_eq!(i["board"]["model"], "Arduino UNO Q");
    assert_eq!(i["board"]["family"], "UNO Q");
    assert_eq!(i["board"]["soc"], "QRB2210");
    assert_eq!(i["kernel"]["release"], "6.16.7-arduino");
    assert_eq!(i["kernel"]["compiler"], "aarch64-linux-gnu-gcc (GCC) 14.2.0, GNU ld 2.44");
    assert_eq!(i["cpu"]["types"][0]["name"], "Cortex-A53");
    assert_eq!(i["cpu"]["max_mhz"], 2016.0);
    let fw = i["firmware"].as_array().unwrap();
    let find = |kind: &str| fw.iter().find(|e| e["kind"] == kind).cloned().unwrap();
    let cdsp = find("coprocessor");
    assert_eq!(cdsp["name"], "cdsp");
    assert_eq!(cdsp["version"], "qcom/qcm2290/cdsp.mbn");
    assert_eq!(cdsp["state"], "running");
    assert_eq!(find("boot")["version"], "UEFI-2.1");
    assert_eq!(find("storage")["name"], "MMC DG4016");
    assert_eq!(find("storage")["version"], "0x0300000000000000");
    assert_eq!(find("gpu")["version"], "Adreno702v1");

    let mut c = Collector::new(sys, 5);
    c.sample(0);
    write(&root, "proc/stat", "cpu  200 0 200 1500 100 0 0 0\ncpu0 150 0 50 500 0 0 0 0\ncpu1 50 0 150 1000 100 0 0 0\n");
    std::thread::sleep(Duration::from_millis(20));
    let m = to_json(&c.sample(1));
    assert_eq!(m["cpu"]["usage"], 20.0);
    assert_eq!(m["cpu"]["cores"][0]["usage"], 50.0);
    assert_eq!(m["cpu"]["cores"][0]["mhz"], 1805.0);
    assert_eq!(m["mem"]["percent"], 50.0);
    assert_eq!(m["temps"]["max"], 51.2);
    assert_eq!(m["gpu"]["busy"], 37.0);
    assert_eq!(m["gpu"]["freq_mhz"], 845.0);
    assert_eq!(m["gpu"]["freq_max_mhz"], 1123.0);
    assert_eq!(m["npu"]["present"], true);
    assert_eq!(m["npu"]["state"], "running");
    assert!(m["npu"]["name"].as_str().unwrap().contains("cdsp"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn os_release_and_container_marker() {
    let root = fresh_root("os");
    write(&root, "etc/os-release", "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nNAME=\"Debian GNU/Linux\"\nID=debian\nVERSION_ID=\"13\"\nBUILD_ID=2025-10\n");
    let sys = Sys::new(root.to_str().unwrap());
    let i = to_json(&info::collect(&sys));
    assert_eq!(i["os"]["name"], "Debian GNU/Linux 13 (trixie)");
    assert_eq!((&i["os"]["id"], &i["os"]["version"], &i["os"]["build"]), (&json!("debian"), &json!("13"), &json!("2025-10")));
    assert_eq!((&i["scope"], &i["os"]["is_container_image"]), (&json!("host"), &json!(false)));

    // Inside the App Lab container the OS is the Python image's, and the dashboard says so.
    write(&root, ".dockerenv", "");
    let i = to_json(&info::collect(&sys));
    assert_eq!((&i["scope"], &i["os"]["is_container_image"]), (&json!("container"), &json!(true)));
    let m = to_json(&Collector::new(sys, 1).sample(0));
    assert_eq!(m["scope"], "container");

    // /usr/lib/os-release is the fallback, and NAME replaces a missing PRETTY_NAME.
    let _ = fs::remove_file(root.join("etc/os-release"));
    write(&root, "usr/lib/os-release", "NAME=Yocto\n");
    assert_eq!(to_json(&info::collect(&Sys::new(root.to_str().unwrap())))["os"]["name"], "Yocto");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn probe_lists_what_it_found() {
    let root = fake_uno_q("probe");
    let p = crate::accel::probe(&Sys::new(root.to_str().unwrap()));
    assert_eq!(p["gpu"]["name"], "Adreno702v1");
    assert_eq!(p["gpu"]["present"], true);
    assert_eq!(p["gpu"]["freq_mhz"], 845.0);
    assert_eq!(p["npu"]["remoteproc"], "sys/class/remoteproc/remoteproc0");
    assert_eq!(p["remoteproc"][0]["state"], "running");
    assert_eq!(p["thermal_zones"].as_array().unwrap().len(), 2);
    assert_eq!(p["thermal_zones"][1], json!({ "zone": "thermal_zone1", "type": "gpu-thermal", "temp": "51200" }));
    assert!(p["kgsl_files"].as_array().unwrap().iter().any(|f| f == "gpu_model"));
    // A tree with nothing in it still answers, with empty lists.
    let empty = crate::accel::probe(&Sys::new("/definitely/not/here"));
    assert_eq!(empty["gpu"]["present"], false);
    assert_eq!(empty["thermal_zones"], json!([]));
    let _ = fs::remove_dir_all(&root);
}

/// Adds what changes between two samples: counters, processes, network, disk.
fn runtime_files(root: &Path, second: bool) {
    let (rx, tx) = if second { (623_456, 704_321) } else { (123_456, 654_321) };
    let (rd, wr) = if second { (12_048, 6_096) } else { (2_048, 4_096) };
    let (python_u, python_s) = if second { (1_300, 250) } else { (1_000, 200) };
    let init_u = if second { 110 } else { 100 };

    write(root, "proc/uptime", "12345.67 4000.00\n");
    write(root, "proc/stat", if second {
        "cpu  200 0 200 1500 100 0 0 0\ncpu0 150 0 50 500 0 0 0 0\ncpu1 50 0 150 1000 100 0 0 0\n"
    } else {
        "cpu  100 0 100 800 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\n"
    });
    write(root, "proc/net/dev", &format!(
        "Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n    lo:    100       1    0    0    0     0          0         0      100       1    0    0    0     0       0          0\n wlan0:{rx}   10    0    0    0     0          0         0   {tx}   20    0    0    0     0       0          0\n"
    ));
    write(root, "proc/net/wireless", "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n wlan0: 0000   54.  -56.  -256        0      0      0      0      0        0\n");
    write(root, "proc/diskstats", &format!(
        " 179       0 mmcblk0 1000 0 {rd} 10 500 0 {wr} 20 0 30 30\n 179       1 mmcblk0p1 1 0 8 0 0 0 0 0 0 0 0\n   7       0 loop0 1 0 8 0 0 0 0 0 0 0 0\n"
    ));
    write(root, "proc/self/mounts", "/dev/mmcblk0p68 / ext4 rw 0 0\n/dev/mmcblk0p1 /boot vfat rw 0 0\n");
    write(root, "sys/class/net/wlan0/operstate", "up\n");
    write(root, "sys/class/net/wlan0/address", "aa:bb:cc:dd:ee:ff\n");
    mkdir(root, "sys/block/zram0");

    struct Proc {
        pid: u32,
        /// The command as /proc/<pid>/stat gives it.
        stat_comm: &'static str,
        /// The /proc/<pid>/comm file; None: it is missing (the process just exited).
        comm: Option<&'static str>,
        utime: u32,
        stime: u32,
        threads: u32,
        rss_pages: u32,
    }
    let procs = [
        Proc { pid: 1, stat_comm: "systemd", comm: Some("systemd"), utime: init_u, stime: 20, threads: 1, rss_pages: 500 },
        Proc { pid: 42, stat_comm: "python3", comm: Some("python3"), utime: python_u, stime: python_s, threads: 4, rss_pages: 20_000 },
        Proc { pid: 100, stat_comm: "sleep", comm: None, utime: 5, stime: 0, threads: 1, rss_pages: 90 },
    ];
    for Proc { pid, stat_comm, comm, utime, stime, threads, rss_pages } in procs {
        write(root, &format!("proc/{pid}/stat"), &format!(
            "{pid} ({stat_comm}) S 1 {pid} {pid} 0 -1 4194560 100 0 0 0 {utime} {stime} 0 0 20 0 {threads} 0 12345 1000000 {rss_pages} 18446744073709551615\n"
        ));
        if let Some(comm) = comm {
            write(root, &format!("proc/{pid}/comm"), &format!("{comm}\n"));
        }
        for t in 0..threads {
            mkdir(root, &format!("proc/{pid}/task/{}", pid + t));
        }
    }
}

#[test]
fn golden_uno_q() {
    let root = fake_uno_q("golden");
    runtime_files(&root, false);
    let sys = Sys::new(root.to_str().unwrap());

    let mut info = to_json(&info::collect(&sys));
    // Depend on the machine running the test, not on the fixture.
    for path in [&["kernel", "arch"][..], &["network", "addresses"], &["collector"]] {
        remove_path(&mut info, path);
    }

    let mut c = Collector::new(sys, 2);
    let t0 = Instant::now();
    let mut first = to_json(&c.sample_at(1_000, t0));
    runtime_files(&root, true);
    let mut second = to_json(&c.sample_at(6_000, t0 + Duration::from_secs(5)));
    // statvfs gives real numbers (or nothing on Windows).
    for m in [&mut first, &mut second] {
        remove_path(m, &["disk", "usage"]);
    }

    assert_golden("uno_q.json", UNO_Q_GOLDEN, &json!({ "info": info, "first": first, "second": second }));
    let _ = fs::remove_dir_all(&root);
}

/// A VENTUNO Q-shaped tree: 48 thermal zones (40 in the SoC, 8 on the PMICs, as in the README)
/// including the unreadable values some zones report. Names and values are synthetic.
#[test]
fn ventuno_q_fixture() {
    let root = fresh_root("ventuno");
    write(&root, "sys/firmware/devicetree/base/model", "Arduino VENTUNO Q\0");
    write(&root, "sys/devices/soc0/machine", "QCS8275\n");
    write(&root, "proc/stat", "cpu  100 0 100 800 0 0 0 0\n");
    write(&root, "proc/meminfo", "MemTotal: 16000 kB\nMemAvailable: 4000 kB\n");
    let mut expected = Vec::new();
    for i in 0..48 {
        let name = if i < 40 { format!("soc-{i}-thermal") } else { format!("pmic-{}-thermal", i - 40) };
        let temp = match i {
            44 => "100".to_string(),      // 0.1 °C: millidegrees even when small
            45 => "0".to_string(),        // no reading
            46 => "-300000".to_string(),  // out of range
            47 => "99900".to_string(),    // the hottest
            _ => (40_000 + i * 100).to_string(),
        };
        write(&root, &format!("sys/class/thermal/thermal_zone{i}/type"), &format!("{name}\n"));
        write(&root, &format!("sys/class/thermal/thermal_zone{i}/temp"), &format!("{temp}\n"));
        if i != 45 && i != 46 {
            expected.push(name);
        }
    }

    let sys = Sys::new(root.to_str().unwrap());
    let i = to_json(&info::collect(&sys));
    assert_eq!(i["board"]["family"], "VENTUNO Q");
    assert_eq!(i["board"]["soc"], "QCS8275");

    let mut c = Collector::new(sys, 3);
    let m = to_json(&c.sample(0));
    let names: Vec<&str> = m["temps"]["zones"].as_array().unwrap().iter().map(|z| z["name"].as_str().unwrap()).collect();
    // thermal_zone2 comes before thermal_zone10: numeric order, not alphabetical.
    assert_eq!(names, expected.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(names.len(), 46);
    assert_eq!(m["temps"]["zones"][44]["c"], 0.1);
    assert_eq!(m["temps"]["max"], 99.9);

    let _ = fs::remove_dir_all(&root);
}

/// Processes holding a GPU / NPU file descriptor: needs real symlinks, so unix only.
#[cfg(unix)]
#[test]
fn accel_users_and_drm_busy() {
    use std::os::unix::fs::symlink;

    let root = fresh_root("accel");
    write(&root, "proc/stat", "cpu  100 0 100 800 0 0 0 0\n");
    for (pid, comm) in [(7, "render"), (8, "dsp-client"), (9, "idle")] {
        write(&root, &format!("proc/{pid}/stat"), &format!("{pid} ({comm}) S 1 {pid} {pid} 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 1 1 1 0\n"));
        mkdir(&root, &format!("proc/{pid}/fd"));
    }
    symlink("/dev/dri/renderD128", root.join("proc/7/fd/3")).unwrap();
    symlink("/dev/null", root.join("proc/7/fd/4")).unwrap();
    symlink("/dev/fastrpc-cdsp", root.join("proc/8/fd/5")).unwrap();
    symlink("/dev/fastrpc-adsp", root.join("proc/9/fd/5")).unwrap();
    let fdinfo = |ns: u64| format!("pos:\t0\ndrm-driver:\tmsm\ndrm-client-id:\t5\ndrm-engine-gpu:\t{ns} ns\n");
    write(&root, "proc/7/fdinfo/3", &fdinfo(0));

    let mut c = Collector::new(Sys::new(root.to_str().unwrap()), 8);
    let t0 = Instant::now();
    c.sample_at(0, t0);
    write(&root, "proc/7/fdinfo/3", &fdinfo(1_000_000_000));
    let m = to_json(&c.sample_at(2_000, t0 + Duration::from_secs(2)));

    // 1 s of engine time over 2 s = 50 %, measured from fdinfo since no sysfs file exists.
    assert_eq!(m["gpu"]["busy"], 50.0);
    assert_eq!(m["gpu"]["busy_source"], "fdinfo");
    assert_eq!(m["gpu"]["present"], true);
    assert_eq!(m["gpu"]["users"], json!([{ "pid": 7, "name": "render", "kind": "gpu" }]));
    assert_eq!(m["npu"]["users"], json!([{ "pid": 8, "name": "dsp-client", "kind": "npu" }]));
    assert_eq!(m["procs"]["count"], 3);

    let _ = fs::remove_dir_all(&root);
}

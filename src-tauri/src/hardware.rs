// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! Detection of this machine's OS, CPU, memory, free disk and GPU backend.

use serde::Serialize;
use std::path::Path;
use std::process::Command;
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, RefreshKind, System};

/// Free disk below this many bytes triggers a warning before a run.
pub const LOW_DISK_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Available memory below this many bytes triggers a warning before a run.
pub const LOW_MEMORY_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub memory_mb: Option<u64>,
    pub driver: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Cuda,
    Mps,
    Cpu,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalInfo {
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub hostname: String,
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub memory_total: u64,
    pub memory_available: u64,
    pub disk_path: String,
    pub disk_total: u64,
    pub disk_free: u64,
    pub backend: Backend,
    pub gpus: Vec<Gpu>,
    pub warnings: Vec<String>,
}

/// Parses `nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader,nounits`.
pub fn parse_nvidia_smi(out: &str) -> Vec<Gpu> {
    out.lines()
        .filter_map(|l| {
            let mut parts = l.split(',').map(str::trim);
            let name = parts.next().filter(|s| !s.is_empty())?.to_string();
            let memory_mb = parts.next().and_then(|m| m.parse().ok());
            let driver = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
            Some(Gpu { name, memory_mb, driver })
        })
        .collect()
}

fn nvidia_gpus() -> Vec<Gpu> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total,driver_version", "--format=csv,noheader,nounits"])
        .output();
    match out {
        Ok(o) if o.status.success() => parse_nvidia_smi(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

/// True on Apple Silicon, where PyTorch can use the MPS backend.
pub fn is_apple_silicon() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// Picks the backend from what was found: CUDA wins, then MPS, then CPU.
pub fn pick_backend(nvidia: &[Gpu], apple_silicon: bool) -> Backend {
    if !nvidia.is_empty() {
        Backend::Cuda
    } else if apple_silicon {
        Backend::Mps
    } else {
        Backend::Cpu
    }
}

/// Free and total bytes of the disk that holds `path` (longest matching mount point).
pub fn disk_for(path: &Path) -> Option<(String, u64, u64)> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let disks = Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|d| path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| (d.mount_point().display().to_string(), d.total_space(), d.available_space()))
}

pub fn warnings(disk_free: u64, memory_available: u64) -> Vec<String> {
    let gb = |b: u64| b as f64 / 1024f64.powi(3);
    let mut w = Vec::new();
    if disk_free < LOW_DISK_BYTES {
        w.push(format!("Low disk: {:.1} GB free; checkpoints and base models may not fit.", gb(disk_free)));
    }
    if memory_available < LOW_MEMORY_BYTES {
        w.push(format!("Low memory: {:.1} GB available.", gb(memory_available)));
    }
    w
}

/// Detects this machine. `data_dir` decides which disk is reported.
pub fn detect(data_dir: &Path) -> LocalInfo {
    let sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_memory(MemoryRefreshKind::everything())
            .with_cpu(CpuRefreshKind::nothing()),
    )
    .ok();
    let cpus = sys.as_ref().map(|s| s.cpus()).unwrap_or(&[]);
    let cpu_brand = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let cpu_cores = cpus.len();
    let memory_total = sys.as_ref().map_or(0, |s| s.total_memory());
    let (disk_path, disk_total, disk_free) =
        disk_for(data_dir).unwrap_or_else(|| (data_dir.display().to_string(), 0, 0));
    let gpus = nvidia_gpus();
    let apple = is_apple_silicon();
    let backend = pick_backend(&gpus, apple);
    let gpus = if gpus.is_empty() && apple {
        vec![Gpu { name: format!("{cpu_brand} GPU (unified memory)"), memory_mb: None, driver: None }]
    } else {
        gpus
    };
    let memory_available = sys.as_ref().map_or(0, |s| s.available_memory());
    LocalInfo {
        os: System::name().unwrap_or_else(|_| std::env::consts::OS.into()),
        os_version: System::long_os_version().or_else(|_| System::os_version()).unwrap_or_default(),
        arch: std::env::consts::ARCH.into(),
        hostname: System::host_name().unwrap_or_default(),
        cpu_brand,
        cpu_cores,
        memory_total,
        memory_available,
        disk_path,
        disk_total,
        disk_free,
        backend,
        gpus,
        warnings: warnings(disk_free, memory_available),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv() {
        let out = "NVIDIA A100-SXM4-40GB, 40960, 535.104.05\nNVIDIA GeForce RTX 4090, 24564, 550.54\n\n";
        let g = parse_nvidia_smi(out);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "NVIDIA A100-SXM4-40GB");
        assert_eq!(g[0].memory_mb, Some(40960));
        assert_eq!(g[1].driver.as_deref(), Some("550.54"));
        assert!(parse_nvidia_smi("").is_empty());
        assert_eq!(parse_nvidia_smi("Tesla T4, [N/A], ")[0].memory_mb, None);
    }

    #[test]
    fn backend_order() {
        let g = vec![Gpu { name: "x".into(), memory_mb: None, driver: None }];
        assert_eq!(pick_backend(&g, true), Backend::Cuda);
        assert_eq!(pick_backend(&[], true), Backend::Mps);
        assert_eq!(pick_backend(&[], false), Backend::Cpu);
    }

    #[test]
    fn warns_on_low_resources() {
        assert_eq!(warnings(LOW_DISK_BYTES, LOW_MEMORY_BYTES).len(), 0);
        assert_eq!(warnings(1, LOW_MEMORY_BYTES).len(), 1);
        assert_eq!(warnings(1, 1).len(), 2);
    }

    #[test]
    fn detects_this_machine() {
        let dir = std::env::temp_dir();
        let info = detect(&dir);
        assert!(info.memory_total > 0);
        assert!(info.cpu_cores > 0);
        assert!(info.disk_total > 0, "disk for {}", dir.display());
        if is_apple_silicon() {
            assert!(matches!(info.backend, Backend::Mps | Backend::Cuda));
        }
    }
}

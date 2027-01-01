use std::time::{Duration, SystemTime};

pub fn fmt_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

pub fn fmt_elapsed_ms(ms: f64) -> String {
    if ms < 1.0 {
        return "<1 ms".to_owned();
    }
    if ms < 1000.0 {
        return format!("{ms:.0} ms");
    }
    let secs = ms / 1000.0;
    if secs < 60.0 {
        return format!("{secs:.2} s");
    }
    let mins = (secs / 60.0).floor();
    format!("{mins:.0} m {:.1} s", secs - mins * 60.0)
}

pub fn fmt_elapsed(duration: Duration) -> String {
    fmt_elapsed_ms(duration.as_secs_f64() * 1000.0)
}

pub fn fmt_time(time: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = time.into();
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn now_stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

pub fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

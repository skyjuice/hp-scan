use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::Local;
use reqwest::blocking::Client;
use reqwest::header::CONTENT_TYPE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanFormat {
    Jpeg,
    Pdf,
}

impl ScanFormat {
    pub fn mime_type(self) -> &'static str {
        match self {
            ScanFormat::Jpeg => "image/jpeg",
            ScanFormat::Pdf => "application/pdf",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ScanFormat::Jpeg => "jpg",
            ScanFormat::Pdf => "pdf",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ScanFormat::Jpeg => "JPG",
            ScanFormat::Pdf => "PDF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Color,
    Grayscale,
}

impl ColorMode {
    pub fn escl_value(self) -> &'static str {
        match self {
            ColorMode::Color => "RGB24",
            ColorMode::Grayscale => "Grayscale8",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Color => "Color",
            ColorMode::Grayscale => "Grayscale",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSize {
    A4,
    Letter,
    FullGlass,
}

impl PageSize {
    /// Width and height in 1/300th of an inch (ThreeHundredthsOfInches).
    pub fn dimensions_300(self) -> (u32, u32) {
        match self {
            PageSize::A4 => (2480, 3508),
            PageSize::Letter => (2550, 3300),
            PageSize::FullGlass => (2550, 3508),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PageSize::A4 => "A4",
            PageSize::Letter => "Letter",
            PageSize::FullGlass => "Full Glass",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub format: ScanFormat,
    pub color_mode: ColorMode,
    pub dpi: u32,
    pub page_size: PageSize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            format: ScanFormat::Jpeg,
            color_mode: ColorMode::Color,
            dpi: 300,
            page_size: PageSize::A4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScannerInfo {
    pub name: String,
    pub base_url: String, // e.g. "http://NPIC1B64D-3.local:80/eSCL"
    pub state: String,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub file_path: PathBuf,
    pub format: ScanFormat,
    pub bytes: Vec<u8>,
    pub timestamp: String,
}

fn http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

/// Run a command and kill it after `timeout`, returning stdout collected so far.
fn run_with_timeout(program: &str, args: &[&str], timeout: Duration) -> String {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return String::new();
    };

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => break,
        }
    }

    child
        .wait_with_output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Discover an AirScan / eSCL scanner on the local network using macOS Bonjour (`dns-sd`).
pub fn discover_scanner(manual_host: Option<&str>) -> Result<ScannerInfo, String> {
    // 1. If user specified a manual host/URL, try it first.
    if let Some(host) = manual_host.map(str::trim).filter(|s| !s.is_empty()) {
        let base_url = normalize_base_url(host);
        return probe_scanner(&base_url);
    }

    // 2. Browse `_uscan._tcp` via macOS `dns-sd`.
    let browse_out = run_with_timeout("dns-sd", &["-B", "_uscan._tcp", "local."], Duration::from_millis(1200));
    let mut instance_names: Vec<String> = Vec::new();
    for line in browse_out.lines() {
        if let Some(idx) = line.find("_uscan._tcp.") {
            let name = line[idx + "_uscan._tcp.".len()..].trim();
            if !name.is_empty() && !instance_names.iter().any(|n| n == name) {
                instance_names.push(name.to_string());
            }
        }
    }

    for instance in &instance_names {
        let lookup_out = run_with_timeout(
            "dns-sd",
            &["-L", instance, "_uscan._tcp", "local."],
            Duration::from_millis(1200),
        );
        if let Some((host, port, rs)) = parse_dnssd_lookup(&lookup_out) {
            let rs_clean = rs.trim_matches('/');
            let base_url = format!("http://{host}:{port}/{rs_clean}");
            if let Ok(info) = probe_scanner(&base_url) {
                return Ok(info);
            }
        }
    }

    Err("No eSCL scanner found on the local network. Make sure your printer is powered on and connected to Wi-Fi, or enter its IP/hostname under Scanner Address.".to_string())
}

fn normalize_base_url(input: &str) -> String {
    let trimmed = input.trim().trim_end_matches('/');
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    if with_scheme.to_lowercase().ends_with("/escl") {
        with_scheme
    } else {
        format!("{with_scheme}/eSCL")
    }
}

fn parse_dnssd_lookup(output: &str) -> Option<(String, u16, String)> {
    let mut host_port: Option<(String, u16)> = None;
    let mut rs = "eSCL".to_string();

    for line in output.lines() {
        if let Some(idx) = line.find("can be reached at ") {
            let rest = &line[idx + "can be reached at ".len()..];
            let token = rest.split_whitespace().next()?;
            let (host_raw, port_str) = token.rsplit_once(':')?;
            let host = host_raw.trim_end_matches('.').to_string();
            let port = port_str.parse::<u16>().ok()?;
            host_port = Some((host, port));
        }
        for part in line.split_whitespace() {
            if let Some(val) = part.strip_prefix("rs=") {
                if !val.is_empty() {
                    rs = val.to_string();
                }
            }
        }
    }

    host_port.map(|(h, p)| (h, p, rs))
}

fn extract_xml_tag(xml: &str, tag_suffix: &str) -> Option<String> {
    // Matches `<pwg:MakeAndModel>...</pwg:MakeAndModel>` or `<MakeAndModel>...</MakeAndModel>`
    let open_pattern = format!("{tag_suffix}>");
    let start_pos = xml.find(&open_pattern)? + open_pattern.len();
    let rest = &xml[start_pos..];
    let end_pos = rest.find('<')?;
    let val = rest[..end_pos].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

pub fn probe_scanner(base_url: &str) -> Result<ScannerInfo, String> {
    let client = http_client(5)?;
    let cap_url = format!("{base_url}/ScannerCapabilities");
    let cap_xml = client
        .get(&cap_url)
        .send()
        .map_err(|e| format!("Could not reach scanner at {base_url}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Scanner returned error: {e}"))?
        .text()
        .map_err(|e| format!("Failed to read scanner capabilities: {e}"))?;

    let name = extract_xml_tag(&cap_xml, "MakeAndModel")
        .unwrap_or_else(|| "HP eSCL Scanner".to_string());

    let state = client
        .get(format!("{base_url}/ScannerStatus"))
        .send()
        .ok()
        .and_then(|r| r.text().ok())
        .and_then(|xml| extract_xml_tag(&xml, "State"))
        .unwrap_or_else(|| "Idle".to_string());

    Ok(ScannerInfo {
        name,
        base_url: base_url.to_string(),
        state,
    })
}

pub fn scan_and_save(
    base_url: &str,
    options: &ScanOptions,
    save_dir: &Path,
) -> Result<ScanResult, String> {
    let client = http_client(90)?;
    let (width, height) = options.page_size.dimensions_300();

    let scan_settings_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScanSettings xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <pwg:Version>2.63</pwg:Version>
  <scan:Intent>Document</scan:Intent>
  <pwg:ScanRegions>
    <pwg:ScanRegion>
      <pwg:Height>{height}</pwg:Height>
      <pwg:ContentRegionUnits>escl:ThreeHundredthsOfInches</pwg:ContentRegionUnits>
      <pwg:Width>{width}</pwg:Width>
      <pwg:XOffset>0</pwg:XOffset>
      <pwg:YOffset>0</pwg:YOffset>
    </pwg:ScanRegion>
  </pwg:ScanRegions>
  <pwg:InputSource>Platen</pwg:InputSource>
  <scan:ColorMode>{color}</scan:ColorMode>
  <scan:XResolution>{dpi}</scan:XResolution>
  <scan:YResolution>{dpi}</scan:YResolution>
  <pwg:DocumentFormat>{mime}</pwg:DocumentFormat>
</scan:ScanSettings>"#,
        height = height,
        width = width,
        color = options.color_mode.escl_value(),
        dpi = options.dpi,
        mime = options.format.mime_type(),
    );

    let jobs_url = format!("{base_url}/ScanJobs");
    let resp = client
        .post(&jobs_url)
        .header(CONTENT_TYPE, "text/xml")
        .body(scan_settings_xml)
        .send()
        .map_err(|e| format!("Failed to start scan job: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().unwrap_or_default();
        return Err(format!("Scanner rejected scan job ({status}): {body}"));
    }

    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| "Scanner did not return a job Location header".to_string())?
        .to_string();

    let doc_url = if location.starts_with("http://") || location.starts_with("https://") {
        format!("{}/NextDocument", location.trim_end_matches('/'))
    } else {
        // Resolve relative Location against scheme + host from base_url
        let origin = base_url
            .find("/eSCL")
            .map(|i| &base_url[..i])
            .unwrap_or(base_url);
        format!(
            "{}/{}/NextDocument",
            origin.trim_end_matches('/'),
            location.trim_matches('/')
        )
    };

    // Poll NextDocument — scanner may return 503 while warming up or moving the scan head.
    let mut last_err = String::new();
    let mut bytes_opt: Option<Vec<u8>> = None;

    for _attempt in 0..30 {
        match client.get(&doc_url).send() {
            Ok(doc_resp) => {
                let status = doc_resp.status();
                if status.is_success() {
                    let bytes = doc_resp
                        .bytes()
                        .map_err(|e| format!("Failed downloading scanned document: {e}"))?
                        .to_vec();
                    if bytes.is_empty() {
                        return Err("Scanner returned an empty document.".to_string());
                    }
                    bytes_opt = Some(bytes);
                    break;
                } else if status.as_u16() == 503 {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                } else {
                    last_err = format!("Unexpected status {status} while fetching scan");
                    break;
                }
            }
            Err(e) => {
                last_err = format!("Error fetching scanned document: {e}");
                break;
            }
        }
    }

    let bytes = bytes_opt.ok_or_else(|| {
        if last_err.is_empty() {
            "Timed out waiting for scanner to finish.".to_string()
        } else {
            last_err
        }
    })?;

    // Save to disk with date-based filename: YYYY-MM-DD_HH-MM-SS.ext
    std::fs::create_dir_all(save_dir)
        .map_err(|e| format!("Could not create save folder {}: {e}", save_dir.display()))?;

    let now = Local::now();
    let stamp = now.format("%Y-%m-%d_%H-%M-%S").to_string();
    let ext = options.format.extension();

    let mut file_path = save_dir.join(format!("{stamp}.{ext}"));
    let mut counter = 1u32;
    while file_path.exists() {
        file_path = save_dir.join(format!("{stamp}_{counter}.{ext}"));
        counter += 1;
    }

    std::fs::write(&file_path, &bytes)
        .map_err(|e| format!("Failed to save {}: {e}", file_path.display()))?;

    Ok(ScanResult {
        file_path,
        format: options.format,
        bytes,
        timestamp: now.format("%Y-%m-%d %H:%M:%S").to_string(),
    })
}

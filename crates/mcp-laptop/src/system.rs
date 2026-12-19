//! Volume (Core Audio), brightness (WMI), Wi-Fi / Bluetooth radios (Windows.Devices.Radios), battery and memory.
//! Every setter reads the value back so the caller can say what is true now, not what it hoped for.

use serde::Serialize;

#[cfg(windows)]
fn endpoint() -> Result<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume, String> {
    use windows::Win32::Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    let e = |x: windows::core::Error| format!("audio: {}", x.message());
    // SAFETY: COM calls; already-initialised COM on this thread is fine.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).map_err(e)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).map_err(e)
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Volume {
    pub level: u32,
    pub muted: bool,
}

#[cfg(windows)]
pub fn volume() -> Result<Volume, String> {
    let v = endpoint()?;
    let e = |x: windows::core::Error| format!("audio: {}", x.message());
    // SAFETY: COM getters.
    unsafe { Ok(Volume { level: (v.GetMasterVolumeLevelScalar().map_err(e)? * 100.0).round() as u32, muted: v.GetMute().map_err(e)?.as_bool() }) }
}

/// Sets the exact level (0-100). Asking for a level above 0 also unmutes: you asked to hear it.
#[cfg(windows)]
pub fn set_volume(level: u32) -> Result<Volume, String> {
    crate::control::check_stop()?;
    let v = endpoint()?;
    let e = |x: windows::core::Error| format!("audio: {}", x.message());
    // SAFETY: COM setters with a null event context.
    unsafe {
        v.SetMasterVolumeLevelScalar(level.min(100) as f32 / 100.0, std::ptr::null()).map_err(e)?;
        if level > 0 {
            v.SetMute(false, std::ptr::null()).map_err(e)?;
        }
    }
    volume()
}

#[cfg(windows)]
pub fn set_mute(mute: bool) -> Result<Volume, String> {
    crate::control::check_stop()?;
    let v = endpoint()?;
    // SAFETY: COM setter.
    unsafe { v.SetMute(mute, std::ptr::null()).map_err(|x| format!("audio: {}", x.message()))? };
    volume()
}

fn powershell(script: &str) -> Result<String, String> {
    let out = crate::apps::hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]))
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().lines().next().unwrap_or("failed").to_string())
    }
}

/// Built-in screen brightness 0-100 (laptop panels; external monitors usually do not expose it).
pub fn brightness() -> Result<u32, String> {
    powershell("(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction Stop | Select-Object -First 1).CurrentBrightness")?
        .parse()
        .map_err(|_| "this screen does not report its brightness".to_string())
}

pub fn set_brightness(level: u32) -> Result<u32, String> {
    crate::control::check_stop()?;
    let l = level.min(100);
    powershell(&format!(
        "Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness={l}}} | Out-Null"
    ))
    .map_err(|e| format!("could not set brightness: {e}"))?;
    std::thread::sleep(std::time::Duration::from_millis(250));
    brightness()
}

#[derive(Debug, Clone, Serialize)]
pub struct Radio {
    pub kind: String,
    pub name: String,
    pub on: bool,
}

#[cfg(windows)]
fn radios_raw() -> Result<Vec<windows::Devices::Radios::Radio>, String> {
    use windows::Devices::Radios::Radio;
    let e = |x: windows::core::Error| format!("radios: {}", x.message());
    let list = Radio::GetRadiosAsync().map_err(e)?.join().map_err(e)?;
    Ok(list.into_iter().collect())
}

#[cfg(windows)]
pub fn radios() -> Result<Vec<Radio>, String> {
    use windows::Devices::Radios::{RadioKind, RadioState};
    let mut out = vec![];
    for r in radios_raw()? {
        let kind = match r.Kind().map_err(|e| e.message())? {
            RadioKind::WiFi => "wifi",
            RadioKind::Bluetooth => "bluetooth",
            RadioKind::MobileBroadband => "mobile",
            _ => "other",
        };
        out.push(Radio { kind: kind.into(), name: r.Name().map(|n| n.to_string()).unwrap_or_default(), on: r.State().map(|s| s == RadioState::On).unwrap_or(false) });
    }
    Ok(out)
}

/// Turns the Wi-Fi or Bluetooth radio on/off (the same switch as in Quick Settings) and reads it back.
#[cfg(windows)]
pub fn set_radio(kind: &str, on: bool) -> Result<bool, String> {
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
    crate::control::check_stop()?;
    let e = |x: windows::core::Error| format!("radios: {}", x.message());
    let want = match kind {
        "wifi" => RadioKind::WiFi,
        "bluetooth" => RadioKind::Bluetooth,
        _ => return Err(format!("unknown radio {kind} (wifi or bluetooth)")),
    };
    if Radio::RequestAccessAsync().map_err(e)?.join().map_err(e)? != RadioAccessStatus::Allowed {
        return Err("Windows does not allow apps to switch radios (Settings > Privacy > Radios)".into());
    }
    let r = radios_raw()?
        .into_iter()
        .find(|r| r.Kind().ok() == Some(want))
        .ok_or_else(|| format!("this laptop has no {kind} radio (or it is switched off in hardware)"))?;
    r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).map_err(e)?.join().map_err(e)?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    Ok(r.State().map(|s| s == RadioState::On).unwrap_or(false))
}

#[derive(Debug, Clone, Serialize)]
pub struct Health {
    pub battery_percent: Option<u32>,
    pub charging: Option<bool>,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
}

#[cfg(windows)]
pub fn health() -> Health {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: out structs are zeroed and sized.
    unsafe {
        let mut p: SYSTEM_POWER_STATUS = std::mem::zeroed();
        GetSystemPowerStatus(&mut p);
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        let gb = |b: u64| (b as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
        Health {
            battery_percent: (p.BatteryLifePercent != 255).then_some(p.BatteryLifePercent as u32),
            charging: (p.ACLineStatus != 255).then_some(p.ACLineStatus == 1),
            ram_used_gb: gb(m.ullTotalPhys - m.ullAvailPhys),
            ram_total_gb: gb(m.ullTotalPhys),
        }
    }
}

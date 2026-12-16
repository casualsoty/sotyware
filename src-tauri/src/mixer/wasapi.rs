//! The volume mixer on Windows (ADR-066), through the Core Audio APIs that
//! Windows' own volume mixer uses: the default render endpoint's
//! `IAudioEndpointVolume` for the output, and its audio sessions
//! (`IAudioSessionManager2`, `ISimpleAudioVolume`) for the programs.
//!
//! Every call runs on a blocking thread of its own choosing, so each one
//! enters the multithreaded COM apartment for its duration ([`Com`]) and
//! asks for the default device again: a device plugged in or removed
//! meanwhile is simply what the next call sees.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR};

use super::model::{self, AudioError, Channel, ChannelId, Mixer, OUTPUT_ID, SYSTEM_KEY, Session};

/// The Core Audio backend.
pub struct Wasapi;

impl super::AudioBackend for Wasapi {
    fn read(&self) -> Result<Mixer, AudioError> {
        let _com = Com::enter()?;
        let device = default_device()?;
        Ok(Mixer {
            output: Some(output_of(&device)?),
            apps: model::group_sessions(
                &sessions(&device)?
                    .iter()
                    .map(|(s, _)| s.clone())
                    .collect::<Vec<_>>(),
            ),
        })
    }

    fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError> {
        let _com = Com::enter()?;
        let device = default_device()?;
        let scalar = model::scalar_from_level(level);
        match id {
            ChannelId::Output => {
                let endpoint = endpoint_volume(&device)?;
                // SAFETY: a valid interface; a null event context is allowed.
                unsafe { endpoint.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }
                    .map_err(failed("the output volume could not be set"))
            }
            ChannelId::App(key) => {
                for volume in volumes_of(&device, key)? {
                    // SAFETY: as above.
                    unsafe { volume.SetMasterVolume(scalar, std::ptr::null()) }
                        .map_err(failed("a program's volume could not be set"))?;
                }
                Ok(())
            }
        }
    }

    fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError> {
        let _com = Com::enter()?;
        let device = default_device()?;
        match id {
            ChannelId::Output => {
                let endpoint = endpoint_volume(&device)?;
                // SAFETY: as above.
                unsafe { endpoint.SetMute(muted, std::ptr::null()) }
                    .map_err(failed("the output could not be muted or unmuted"))
            }
            ChannelId::App(key) => {
                for volume in volumes_of(&device, key)? {
                    // SAFETY: as above.
                    unsafe { volume.SetMute(muted, std::ptr::null()) }
                        .map_err(failed("a program could not be muted or unmuted"))?;
                }
                Ok(())
            }
        }
    }
}

fn failed(what: &'static str) -> impl Fn(windows::core::Error) -> AudioError {
    move |e| AudioError::Failed(format!("{what}: {}", e.message()))
}

/// This thread inside the multithreaded apartment until dropped. A thread
/// already in a single-threaded apartment (`RPC_E_CHANGED_MODE`) can still
/// use these interfaces; it is left as it is.
struct Com {
    entered: bool,
}

impl Com {
    fn enter() -> Result<Self, AudioError> {
        // SAFETY: no reserved pointer; balanced by `drop` when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            return Ok(Self { entered: true });
        }
        if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            return Ok(Self { entered: false });
        }
        Err(AudioError::Failed(format!(
            "COM could not be initialized: {}",
            windows::core::Error::from(hr).message()
        )))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: balances the successful `CoInitializeEx` above, on
            // the same thread (the guard is not `Send`).
            unsafe { CoUninitialize() };
        }
    }
}

fn default_device() -> Result<IMMDevice, AudioError> {
    // SAFETY: COM is initialized on this thread (`Com`).
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(failed("the audio devices could not be listed"))?;
    // SAFETY: a valid interface.
    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.map_err(|e| {
        if e.code() == windows::core::HRESULT::from_win32(ERROR_NOT_FOUND.0) {
            AudioError::Unavailable("no audio output device is connected or enabled".to_owned())
        } else {
            failed("the default audio output could not be found")(e)
        }
    })
}

fn endpoint_volume(device: &IMMDevice) -> Result<IAudioEndpointVolume, AudioError> {
    // SAFETY: a valid interface; no activation parameters.
    unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(failed("the output volume could not be opened"))
}

fn output_of(device: &IMMDevice) -> Result<Channel, AudioError> {
    let endpoint = endpoint_volume(device)?;
    // SAFETY: a valid interface.
    let scalar = unsafe { endpoint.GetMasterVolumeLevelScalar() }
        .map_err(failed("the output volume could not be read"))?;
    // SAFETY: a valid interface.
    let muted =
        unsafe { endpoint.GetMute() }.map_err(failed("the output volume could not be read"))?;
    Ok(Channel {
        id: OUTPUT_ID.to_owned(),
        name: device_name(device).unwrap_or_else(|| "Output".to_owned()),
        level: model::level_from_scalar(scalar),
        muted: muted.as_bool(),
        active: true,
    })
}

/// The device's friendly name ("Speakers (Realtek(R) Audio)").
fn device_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: valid interfaces; the PROPVARIANT is cleared and the string
    // freed with the allocator that made them.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let text = PropVariantToStringAlloc(&value).ok();
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        name.filter(|n| !n.is_empty())
    }
}

/// Takes a string Core Audio allocated, frees it.
///
/// # Safety
/// `p` is null or a string from the COM task allocator, used no further.
unsafe fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: per the contract above.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Every audio session on the device that has not expired, with its volume.
fn sessions(device: &IMMDevice) -> Result<Vec<(Session, ISimpleAudioVolume)>, AudioError> {
    let read = failed("the programs playing sound could not be listed");
    // SAFETY: valid interfaces throughout; strings are taken by
    // `take_string`.
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).map_err(&read)?;
        let list = manager.GetSessionEnumerator().map_err(&read)?;
        let count = list.GetCount().map_err(&read)?;
        let mut found = Vec::new();
        for i in 0..count {
            let Ok(control) = list.GetSession(i) else {
                continue;
            };
            let Ok(control) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let state = control.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let system = control.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK;
            let pid = control.GetProcessId().unwrap_or(0);
            let display = control
                .GetDisplayName()
                .ok()
                .and_then(|p| take_string(p))
                // Windows' own sessions name themselves with a resource
                // reference (`@%SystemRoot%\…`), not text.
                .filter(|n| !n.is_empty() && !n.starts_with('@'));
            let (key, name) = if system {
                (SYSTEM_KEY.to_owned(), "System sounds".to_owned())
            } else {
                let name = display
                    .or_else(|| process_name(pid))
                    .unwrap_or_else(|| format!("Process {pid}"));
                (format!("pid-{pid}"), name)
            };
            let level = volume.GetMasterVolume().map_err(&read)?;
            let muted = volume.GetMute().map_err(&read)?;
            found.push((
                Session {
                    key,
                    name,
                    level: model::level_from_scalar(level),
                    muted: muted.as_bool(),
                    active: state == AudioSessionStateActive,
                },
                volume,
            ));
        }
        Ok(found)
    }
}

/// The volumes of one program's sessions; `Gone` if it has none now.
fn volumes_of(device: &IMMDevice, key: &str) -> Result<Vec<ISimpleAudioVolume>, AudioError> {
    let volumes: Vec<ISimpleAudioVolume> = sessions(device)?
        .into_iter()
        .filter(|(s, _)| s.key == key)
        .map(|(_, v)| v)
        .collect();
    if volumes.is_empty() {
        Err(AudioError::Gone)
    } else {
        Ok(volumes)
    }
}

/// A process's executable name, as Windows' mixer shows a program that
/// gives no display name.
fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: the handle is checked and closed; the buffer's length is
    // passed with it and updated to what was written.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        ok.ok()?;
        let path = String::from_utf16_lossy(buf.get(..len as usize)?);
        Some(model::name_from_path(&path)).filter(|n| !n.is_empty())
    }
}

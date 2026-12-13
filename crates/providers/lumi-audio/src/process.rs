use std::{mem::ManuallyDrop, sync::mpsc, time::Duration};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL},
        Media::Audio::*,
        System::{Diagnostics::ToolHelp::*, Variant::VT_BLOB},
    },
    core::{Error, HRESULT, Interface, PROPVARIANT, Result, implement},
};

/// 同名子进程只取根节点。多个独立实例无法可靠区分时保持等待。
fn unique_root(entries: &[(u32, u32)]) -> Option<u32> {
    let mut roots = entries
        .iter()
        .filter(|(_, parent)| !entries.iter().any(|(pid, _)| pid == parent));
    let pid = roots.next()?.0;
    roots.next().is_none().then_some(pid)
}

pub(crate) fn resolve(name: &str) -> Result<Option<u32>> {
    // SAFETY: 快照仅由当前线程访问，每次枚举结束后关闭。
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut entries = Vec::new();
        let mut result = Process32FirstW(snapshot, &mut entry);
        while result.is_ok() {
            let end = entry
                .szExeFile
                .iter()
                .position(|&v| v == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(name) {
                entries.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            result = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot)?;
        Ok(unique_root(&entries))
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Option<&IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// 只激活指定进程树。激活失败时禁止回退到系统混音。
pub(crate) fn activate(pid: u32, interrupted: impl Fn() -> bool) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let (tx, rx) = mpsc::channel();
    let completion: IActivateAudioInterfaceCompletionHandler = Completion(tx).into();
    // SAFETY: VT_BLOB 在激活调用时复制。指向栈内参数的借用变体不能执行 PropVariantClear。
    let op = unsafe {
        let mut raw: windows_core::imp::PROPVARIANT = std::mem::zeroed();
        raw.Anonymous.Anonymous.vt = VT_BLOB.0;
        raw.Anonymous.Anonymous.Anonymous.blob = windows_core::imp::BLOB {
            cbSize: size_of_val(&params) as u32,
            pBlobData: std::ptr::from_mut(&mut params).cast(),
        };
        let value = ManuallyDrop::new(PROPVARIANT::from_raw(raw));
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*value),
            &completion,
        )?
    };
    for _ in 0..60 {
        if interrupted() {
            break;
        }
        if rx.recv_timeout(Duration::from_millis(50)).is_ok() {
            let mut status = HRESULT::default();
            let mut result = None;
            // SAFETY: 回调已通知完成，接口在发起激活的 MTA 线程中提取并使用。
            unsafe {
                op.GetActivateResult(&mut status, &mut result)?;
            }
            status.ok()?;
            return result.ok_or_else(|| Error::from(E_FAIL))?.cast();
        }
    }
    Err(Error::new(E_FAIL, "应用音频激活超时或已取消"))
}

#[test]
fn ambiguous_players_are_never_selected() {
    assert_eq!(unique_root(&[(10, 1), (11, 10)]), Some(10));
    assert_eq!(unique_root(&[(10, 1), (11, 2)]), None);
    assert_eq!(unique_root(&[]), None);
}

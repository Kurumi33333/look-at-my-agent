//! Hook Named Pipe 服务端（B+）：接收 agent-signal-hook 转发的 JSON。
//!
//! 单实例、字节模式、阻塞读；消息按行分隔。收到后放入全局队列，由 UI 线程消费，
//! 避免跨线程访问 Win32 窗口状态。

use std::sync::Mutex;

use windows::{
    core::w,
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::ReadFile,
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_TYPE_BYTE, PIPE_WAIT,
        },
    },
};

pub static QUEUE: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn spawn() {
    std::thread::spawn(|| unsafe {
        loop {
            let pipe: HANDLE = match CreateNamedPipeW(
                w!(r"\\.\pipe\AgentSignal"),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0x0000_0001), // PIPE_ACCESS_INBOUND
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                0,
                64 * 1024,
                0,
                None,
            ) {
                h if !h.is_invalid() => h,
                _ => {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    continue;
                }
            };

            if ConnectNamedPipe(pipe, None).is_ok() {
                let mut buf = vec![0u8; 64 * 1024];
                let mut read = 0u32;
                if ReadFile(pipe, Some(&mut buf), Some(&mut read), None).is_ok() && read > 0 {
                    let text = String::from_utf8_lossy(&buf[..read as usize]).to_string();
                    if let Ok(mut q) = QUEUE.lock() {
                        for line in text.lines().filter(|l| !l.trim().is_empty()) {
                            q.push(line.to_string());
                        }
                    }
                }
                let _ = DisconnectNamedPipe(pipe);
            }
            let _ = windows::Win32::Foundation::CloseHandle(pipe);
        }
    });
}

/// UI 线程取出待处理消息
pub fn drain() -> Vec<String> {
    QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

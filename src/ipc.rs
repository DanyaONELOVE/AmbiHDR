//! AmbiHDR — IPC bridge between the background daemon (owner of the COM port and config.json) and the --ui window.

use crate::config::{save_config, AppConfig};
use crate::serial::worker::{SharedState, WorkerStatus};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcStatus {
    Starting,
    Running {
        port: String,
        rgbw: bool,
        real_fps: u32,
        target_fps: u32,
        crop_pct: u32,
        overloaded: bool,
        is_static: bool,
    },
    Error(String),
}

impl From<&WorkerStatus> for IpcStatus {
    fn from(s: &WorkerStatus) -> Self {
        match s {
            WorkerStatus::Starting => IpcStatus::Starting,
            WorkerStatus::Running {
                port,
                rgbw,
                real_fps,
                target_fps,
                crop_pct,
                overloaded,
                is_static,
            } => IpcStatus::Running {
                port: port.clone(),
                rgbw: *rgbw,
                real_fps: *real_fps,
                target_fps: *target_fps,
                crop_pct: *crop_pct,
                overloaded: *overloaded,
                is_static: *is_static,
            },
            WorkerStatus::Error(e) => IpcStatus::Error(e.clone()),
        }
    }
}

impl From<IpcStatus> for WorkerStatus {
    fn from(s: IpcStatus) -> Self {
        match s {
            IpcStatus::Starting => WorkerStatus::Starting,
            IpcStatus::Running {
                port,
                rgbw,
                real_fps,
                target_fps,
                crop_pct,
                overloaded,
                is_static,
            } => WorkerStatus::Running {
                port,
                rgbw,
                real_fps,
                target_fps,
                crop_pct,
                overloaded,
                is_static,
            },
            IpcStatus::Error(e) => WorkerStatus::Error(e),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub config: AppConfig,
    pub latest_rgb: Vec<[u8; 3]>,
    pub crop_bounds: (f64, f64),
    pub status: IpcStatus,
}

#[derive(Debug, Serialize, Deserialize)]
enum IpcRequest {
    GetState { want_rgb: bool },
    PreviewConfig(AppConfig),
    SaveConfig(AppConfig),
    SwitchProfile(String),
	ShowUi,
    UiClosed,
}

#[derive(Debug, Serialize, Deserialize)]
enum IpcResponse {
    State(TelemetrySnapshot),
    Ack,
}

fn port_file_path() -> PathBuf {
    std::env::temp_dir().join("ambihdr_ipc.port")
}

/// Starts the IPC server inside the background daemon.
pub fn spawn_ipc_server(
    shared: Arc<Mutex<SharedState>>,
    stop_flag: Arc<AtomicBool>,
    on_config_updated: Arc<dyn Fn() + Send + Sync>,
) {
    std::thread::spawn(move || {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        let _ = std::fs::write(port_file_path(), addr.port().to_string());
        let _ = listener.set_nonblocking(true);

        let last_ui_ping = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(10)));

        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let sh = shared.clone();
                    let ping = last_ui_ping.clone();
                    let cb = on_config_updated.clone();
                    std::thread::spawn(move || handle_client(stream, &sh, &ping, &*cb));
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    // If the UI has stopped polling the server for more than 1.5s — turn off preview generation
                    if last_ui_ping.lock().elapsed() > Duration::from_millis(1500) {
                        let mut st = shared.lock();
                        if st.ui_visible {
                            st.ui_visible = false;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }

        let _ = std::fs::remove_file(port_file_path());
    });
}

fn handle_client(
    stream: TcpStream,
    shared: &Arc<Mutex<SharedState>>,
    last_ui_ping: &Arc<Mutex<Instant>>,
    on_config_updated: &(dyn Fn() + Send + Sync),
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut writer = stream;
    let mut line = String::new();

    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let req: IpcRequest = match serde_json::from_str(line.trim()) {
            Ok(r) => r,
            Err(_) => {
                line.clear();
                continue;
            }
        };
        line.clear();

        let resp = match req {
            IpcRequest::GetState { want_rgb } => {
                *last_ui_ping.lock() = Instant::now();
                let mut st = shared.lock();
                st.ui_visible = want_rgb;
                IpcResponse::State(TelemetrySnapshot {
                    config: st.config.clone(),
                    latest_rgb: if want_rgb {
                        st.latest_rgb.clone()
                    } else {
                        Vec::new()
                    },
                    crop_bounds: st.crop_bounds,
                    status: IpcStatus::from(&st.status),
                })
            }
            IpcRequest::PreviewConfig(new_cfg) => {
                *last_ui_ping.lock() = Instant::now();
                {
                    let mut st = shared.lock();
                    st.config = new_cfg;
                    st.config_gen = st.config_gen.wrapping_add(1);
                }
                on_config_updated();
                IpcResponse::Ack
            }
            IpcRequest::SaveConfig(new_cfg) => {
                *last_ui_ping.lock() = Instant::now();
                {
                    let mut st = shared.lock();
                    st.config = new_cfg.clone();
                    st.config_gen = st.config_gen.wrapping_add(1);
                }
                let _ = save_config(&new_cfg);
                on_config_updated();
                IpcResponse::Ack
            }
            IpcRequest::SwitchProfile(target_name) => {
                *last_ui_ping.lock() = Instant::now();
                let cfg_to_save = {
                    let mut st = shared.lock();
                    if st.config.profiles.iter().any(|(n, _)| n == &target_name) {
                        st.config.active_profile = target_name;
                        st.config_gen = st.config_gen.wrapping_add(1);
                    }
                    st.config.clone()
                };
                let _ = save_config(&cfg_to_save);
                on_config_updated();
                IpcResponse::Ack
            }
            IpcRequest::ShowUi => {
                shared.lock().ui_visible = true;
                on_config_updated();
                IpcResponse::Ack
            }
            IpcRequest::UiClosed => {
                shared.lock().ui_visible = false;
                IpcResponse::Ack
            }
        };

        if let Ok(mut encoded) = serde_json::to_string(&resp) {
            encoded.push('\n');
            if writer.write_all(encoded.as_bytes()).is_err() {
                break;
            }
        }
    }
}

/// Client for the --ui window.
pub struct IpcClient {
    stream: Option<TcpStream>,
}

impl IpcClient {
    pub fn connect() -> Self {
        let mut client = Self { stream: None };
        client.ensure_connected();
        client
    }

    fn ensure_connected(&mut self) -> bool {
        if self.stream.is_some() {
            return true;
        }
        let Ok(raw) = std::fs::read_to_string(port_file_path()) else {
            return false;
        };
        let Ok(port) = raw.trim().parse::<u16>() else {
            return false;
        };
        if let Ok(s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.set_nodelay(true);
            let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
            let _ = s.set_write_timeout(Some(Duration::from_millis(250)));
            self.stream = Some(s);
            return true;
        }
        false
    }

    fn send_req(&mut self, req: &IpcRequest) -> Option<IpcResponse> {
        for _ in 0..2 {
            if !self.ensure_connected() {
                return None;
            }
            let Some(ref mut s) = self.stream else {
                return None;
            };
            let Ok(mut payload) = serde_json::to_string(req) else {
                return None;
            };
            payload.push('\n');
            if s.write_all(payload.as_bytes()).is_err() {
                self.stream = None;
                continue;
            }
            let Ok(clone_s) = s.try_clone() else {
                self.stream = None;
                continue;
            };
            let mut reader = BufReader::new(clone_s);
            let mut resp_line = String::new();
            if reader.read_line(&mut resp_line).unwrap_or(0) > 0 {
                if let Ok(resp) = serde_json::from_str::<IpcResponse>(resp_line.trim()) {
                    return Some(resp);
                }
            }
            self.stream = None;
        }
        None
    }

    pub fn fetch_state(&mut self, want_rgb: bool) -> Option<TelemetrySnapshot> {
        match self.send_req(&IpcRequest::GetState { want_rgb }) {
            Some(IpcResponse::State(st)) => Some(st),
            _ => None,
        }
    }

    pub fn preview_config(&mut self, cfg: &AppConfig) {
        let _ = self.send_req(&IpcRequest::PreviewConfig(cfg.clone()));
    }

    pub fn save_config(&mut self, cfg: &AppConfig) {
        let _ = self.send_req(&IpcRequest::SaveConfig(cfg.clone()));
    }

    pub fn show_ui(&mut self) -> bool {
        matches!(self.send_req(&IpcRequest::ShowUi), Some(IpcResponse::Ack))
    }

    pub fn notify_closed(&mut self) {
        let _ = self.send_req(&IpcRequest::UiClosed);
    }
}
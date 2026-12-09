use crate::config::{data_dir, positive_finite};
use crate::candles::Rates;
use crate::db::Candle;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

const BRIDGE_PY: &str = include_str!("../assets/mt5_bridge.py");
const TICK_PUSH_MQ5: &str = include_str!("../assets/AurumTickPush.mq5");
const CALENDAR_MQ5: &str = include_str!("../assets/AurumCalendar.mq5");
pub const TICK_PUSH_PORT: u16 = 47331;
/// A tick line is ~40 bytes; >64 KB without a newline is not MetaTrader and drops the client.
pub const MAX_PUSH_BUF_BYTES: usize = 64 * 1024;
/// A client must send a valid accepted tick line within 10s (bare newlines/junk do not reset timer).
pub const PUSH_FIRST_LINE_SECS: u64 = 10;
/// Once a valid tick has arrived, a quiet market may go 5 minutes without one.
pub const PUSH_IDLE_SECS: u64 = 300;
const MAX_PUSH_CLIENTS: usize = 4;

fn generate_session_token() -> String {
    let mut buf = [0u8; 32];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        unsafe {
            let status = BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            );
            if status != 0 {
                // Fallback entropy mix if CSPRNG ever failed
                let t = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
                let pid = std::process::id() as u64;
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = ((t.wrapping_mul(6364136223846793005).wrapping_add(pid ^ (i as u64))) >> ((i % 7) * 8)) as u8;
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let t = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((t.wrapping_add(i as u64)) & 0xff) as u8;
        }
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tick {
    pub symbol: String,
    pub time_utc: i64,
    pub time_msc_utc: i64,
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountTrade {
    pub ticket: i64,
    pub symbol: String,
    pub side: String,
    pub kind: String,
    pub volume: f64,
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub profit: Option<f64>,
    pub potential: Option<f64>,
    pub risk: Option<f64>,
    pub swap: f64,
    pub time_utc: i64,
    pub comment: String,
    pub magic: i64,
    pub source: String,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntradayPoint {
    pub time_utc: i64,
    pub cum_pnl: f64,
    pub trade_pnl: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountInfo {
    pub connected: bool,
    pub login: i64,
    pub server: String,
    pub currency: String,
    pub trade_allowed: bool,
    pub balance: f64,
    pub equity: f64,
    pub floating: f64,
    pub margin_free: f64,
    pub margin_used: f64,
    pub margin_level: Option<f64>,
    pub margin_call: f64,
    pub stop_out: f64,
    pub realized_today: f64,
    pub moved_cash_today: f64,
    pub start_balance: f64,
    pub today_pct: Option<f64>,
    pub closed_count_today: i32,
    pub wins_today: i32,
    pub losses_today: i32,
    pub last_loss_utc: i64,
    pub consecutive_losses: i32,
    pub intraday_curve: Vec<IntradayPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolSpec {
    pub contract: f64,
    pub digits: i32,
    pub point: f64,
    pub tick_size: f64,
    pub volume_step: f64,
    pub volume_min: f64,
    pub volume_max: f64,
    pub stops_level_usd: f64,
    pub value_per_lot: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeskPayload {
    pub connected: bool,
    pub symbol: String,
    #[serde(default)]
    pub server_offset: i64,
    pub positions: Vec<AccountTrade>,
    pub orders: Vec<AccountTrade>,
    pub account: Option<AccountInfo>,
    pub spec: Option<SymbolSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickFlow {
    pub window_s: i64,
    pub ticks: i64,
    pub up: i64,
    pub down: i64,
    pub buy_pct: f64,
    pub per_min: f64,
    pub typical_per_min: f64,
    pub activity: Option<f64>,
    pub moved: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedTrade {
    pub position: i64,
    pub symbol: String,
    pub side: String,
    pub volume: f64,
    pub open_price: f64,
    pub close_price: f64,
    pub open_utc: i64,
    pub close_utc: i64,
    pub net: f64,
    pub costs: f64,
    pub reason: String,
    pub closes: i32,
    pub source: String,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilledOrder {
    pub ticket: i64,
    pub side: String,
    pub volume: f64,
    pub price: f64,
    pub tp: f64,
    pub sl: f64,
    pub profit: f64,
    pub loss: f64,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaceOrdersResult {
    pub filled: Vec<FilledOrder>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedOrderResult {
    pub ticket: i64,
    pub kind: String,
    pub price: f64,
    pub volume: f64,
    pub partial: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseTradesResult {
    pub closed: Vec<ClosedOrderResult>,
    pub error: Option<String>,
}

struct BridgeProc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    #[cfg(windows)]
    job_handle: isize,
}

impl Drop for BridgeProc {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{{\"id\":0,\"cmd\":\"shutdown\"}}");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        #[cfg(windows)]
        if self.job_handle != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.job_handle as _);
            }
        }
    }
}

/// Bridge commands that trade (they also carry the session token).
const TRADE_CMDS: [&str; 3] = ["place_orders", "modify_sltp", "close_trades"];
/// Bridge commands that load candle history, which give way to trades (`TradeFirst`).
const HISTORY_CMDS: [&str; 1] = ["rates"];

/// Lets a trading call take the bridge ahead of the next history chunk. Every call shares one
/// bridge process, so a trade could otherwise queue behind a run of history chunks; with this,
/// it waits at most for the call already holding the bridge (a history chunk takes about 5 ms
/// of bridge time, see `CHUNK_BARS` in candles.rs). Ticks and desk reads are not held back.
#[derive(Default)]
struct TradeFirst {
    /// Trading calls between asking for the bridge and finishing.
    waiting: AtomicUsize,
}

impl TradeFirst {
    /// Marks a trading call as waiting for (then holding) the bridge until the turn drops.
    fn trade(&self) -> TradeTurn<'_> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        TradeTurn(self)
    }

    /// Called by a history call before it asks for the bridge: returns once no trading call
    /// is waiting or running.
    fn yield_to_trades(&self) {
        while self.waiting.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// A trading call's claim on the bridge (`TradeFirst::trade`).
struct TradeTurn<'a>(&'a TradeFirst);

impl Drop for TradeTurn<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Mt5Bridge {
    proc: Mutex<Option<BridgeProc>>,
    next_id: AtomicU64,
    symbol: Mutex<String>,
    session_token: String,
    max_order_lots: Mutex<f64>,
    max_batch_lots: Mutex<f64>,
    pub server_offset: AtomicI64,
    pub latest_tick: Mutex<Option<Tick>>,
    pub last_push_ms: AtomicI64,
    pub python_path: Mutex<Option<PathBuf>>,
    /// Trades go before history chunks.
    trade_first: TradeFirst,
    /// Demo mode: every call is refused and no Python process is ever started.
    disabled: bool,
}

impl Mt5Bridge {
    pub fn new(symbol: String, max_order_lots: f64, max_batch_lots: f64) -> Arc<Self> {
        Arc::new(Self::build(symbol, max_order_lots, max_batch_lots, false))
    }

    /// A bridge for demo mode: it never starts the Python worker and refuses every call,
    /// so nothing can reach MetaTrader 5.
    pub fn disabled(symbol: String) -> Arc<Self> {
        Arc::new(Self::build(symbol, 2.0, 5.0, true))
    }

    fn build(symbol: String, max_order_lots: f64, max_batch_lots: f64, disabled: bool) -> Self {
        Self {
            proc: Mutex::new(None),
            next_id: AtomicU64::new(1),
            symbol: Mutex::new(symbol),
            session_token: generate_session_token(),
            max_order_lots: Mutex::new(positive_finite(max_order_lots, 2.0)),
            max_batch_lots: Mutex::new(positive_finite(max_batch_lots, 5.0)),
            server_offset: AtomicI64::new(0),
            latest_tick: Mutex::new(None),
            last_push_ms: AtomicI64::new(0),
            python_path: Mutex::new(None),
            trade_first: TradeFirst::default(),
            disabled,
        }
    }

    pub fn set_symbol(&self, sym: String) {
        *self.symbol.lock() = sym;
    }

    pub fn symbol(&self) -> String {
        self.symbol.lock().clone()
    }

    fn ensure_bridge_script() -> Result<PathBuf, String> {
        let path = data_dir().join("mt5_bridge.py");
        let needs_write = match std::fs::read_to_string(&path) {
            Ok(existing) => existing != BRIDGE_PY,
            Err(_) => true,
        };
        if needs_write {
            std::fs::write(&path, BRIDGE_PY).map_err(|e| format!("Failed writing bridge: {e}"))?;
        }
        Ok(path)
    }

    fn probe_python_has_mt5(py: &Path) -> bool {
        if py != Path::new("python") && py != Path::new("python3") && !py.is_file() {
            return false;
        }
        let mut cmd = Command::new(py);
        cmd.args(["-c", "import MetaTrader5"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        cmd.status().map(|s| s.success()).unwrap_or(false)
    }

    /// Finds a system Python 3.8..=3.13 capable of creating a venv and installing MetaTrader5.
    fn find_compatible_system_python() -> Option<PathBuf> {
        for cand in [PathBuf::from("python"), PathBuf::from("python3")] {
            let mut cmd = Command::new(&cand);
            cmd.args([
                "-c",
                "import sys, venv; sys.exit(0 if (3,8) <= sys.version_info[:2] <= (3,13) else 1)",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            if cmd.status().map(|s| s.success()).unwrap_or(false) {
                return Some(cand);
            }
        }
        None
    }

    pub fn find_python_with_mt5() -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        // 1. Aurum's own private venv or portable embedded Python (100% self-contained)
        candidates.push(data_dir().join("venv").join("Scripts").join("python.exe"));
        candidates.push(data_dir().join("python").join("python.exe"));
        // 2. System Python in PATH
        candidates.push(PathBuf::from("python"));
        candidates.push(PathBuf::from("python3"));
        // 3. Legacy gold-mcp venv fallback if present
        if let Some(docs) = dirs::document_dir() {
            candidates.push(
                docs.join("gold-mcp")
                    .join("backend")
                    .join(".venv")
                    .join("Scripts")
                    .join("python.exe"),
            );
        }

        for cand in candidates {
            if Self::probe_python_has_mt5(&cand) {
                return Some(cand);
            }
        }
        None
    }

    /// Automatic first-run setup: ensures a private Python runtime with `MetaTrader5` exists.
    /// Fast-paths in ~30ms when already installed; otherwise silently creates `%LOCALAPPDATA%\Aurum\venv`
    /// (using system Python 3.8-3.13) OR downloads the official Windows portable Python 3.12 embeddable zip.
    pub async fn ensure_python_runtime<F>(self: &Arc<Self>, report: F) -> Result<PathBuf, String>
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        if let Some(existing) = Self::find_python_with_mt5() {
            *self.python_path.lock() = Some(existing.clone());
            return Ok(existing);
        }

        // Path A: Compatible system Python 3.8-3.13 available -> create private venv & pip install MetaTrader5
        if let Some(sys_py) = Self::find_compatible_system_python() {
            report("First-run setup: creating private MT5 bridge environment…".into());
            let venv_dir = data_dir().join("venv");
            let venv_py = venv_dir.join("Scripts").join("python.exe");
            let sys_py_clone = sys_py.clone();
            let venv_dir_clone = venv_dir.clone();
            let ok_venv = tokio::task::spawn_blocking(move || {
                run_hidden(&sys_py_clone, &["-m", "venv", &venv_dir_clone.to_string_lossy()])
            })
            .await
            .unwrap_or(false);
            if ok_venv && venv_py.is_file() {
                report("First-run setup: installing MetaTrader5 bridge package…".into());
                let vp = venv_py.clone();
                let ok_pip = tokio::task::spawn_blocking(move || {
                    run_hidden(
                        &vp,
                        &[
                            "-m",
                            "pip",
                            "install",
                            "--disable-pip-version-check",
                            "--no-warn-script-location",
                            "--quiet",
                            "MetaTrader5",
                        ],
                    )
                })
                .await
                .unwrap_or(false);
                if ok_pip && Self::probe_python_has_mt5(&venv_py) {
                    *self.python_path.lock() = Some(venv_py.clone());
                    return Ok(venv_py);
                }
            }
        }

        // Path B: No compatible Python installed -> download official Windows x64 embeddable Python 3.12.10
        let py_dir = data_dir().join("python");
        let _ = std::fs::create_dir_all(&py_dir);
        let embed_py = py_dir.join("python.exe");
        let zip_path = py_dir.join("python-embed.zip");
        let get_pip_path = py_dir.join("get-pip.py");

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .user_agent("Aurum/1.0")
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))?;

        if !embed_py.is_file() {
            report("First-run setup: downloading portable Python 3.12 runtime (~11 MB)…".into());
            let resp = client
                .get("https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip")
                .send()
                .await
                .map_err(|e| format!("Could not download Python runtime: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Python download failed (HTTP {})", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("Python download interrupted: {e}"))?;
            std::fs::write(&zip_path, &bytes).map_err(|e| format!("Failed saving zip: {e}"))?;

            report("First-run setup: extracting portable Python runtime…".into());
            let zp = zip_path.clone();
            let pd = py_dir.clone();
            let extracted = tokio::task::spawn_blocking(move || {
                let ps_cmd = format!(
                    "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                    zp.to_string_lossy().replace('\'', "''"),
                    pd.to_string_lossy().replace('\'', "''"),
                );
                run_hidden(
                    Path::new("powershell"),
                    &["-NoProfile", "-NonInteractive", "-Command", &ps_cmd],
                )
            })
            .await
            .unwrap_or(false);
            let _ = std::fs::remove_file(&zip_path);
            if !extracted || !embed_py.is_file() {
                return Err("Could not extract portable Python runtime.".into());
            }

            // Enable `import site` in python312._pth so pip & site-packages work cleanly
            let pth = py_dir.join("python312._pth");
            if let Ok(text) = std::fs::read_to_string(&pth) {
                let updated = text.replace("#import site", "import site");
                let _ = std::fs::write(&pth, updated);
            }
        }

        // Bootstrap pip inside portable Python if missing
        let has_pip = {
            let ep = embed_py.clone();
            tokio::task::spawn_blocking(move || run_hidden(&ep, &["-m", "pip", "--version"]))
                .await
                .unwrap_or(false)
        };
        if !has_pip {
            report("First-run setup: installing pip into portable runtime…".into());
            let resp = client
                .get("https://bootstrap.pypa.io/get-pip.py")
                .send()
                .await
                .map_err(|e| format!("Could not download get-pip.py: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("get-pip download failed (HTTP {})", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("get-pip download interrupted: {e}"))?;
            std::fs::write(&get_pip_path, &bytes)
                .map_err(|e| format!("Failed writing get-pip.py: {e}"))?;

            let ep = embed_py.clone();
            let gp = get_pip_path.clone();
            let ok_gp = tokio::task::spawn_blocking(move || {
                run_hidden(
                    &ep,
                    &[&gp.to_string_lossy(), "--no-warn-script-location", "--quiet"],
                )
            })
            .await
            .unwrap_or(false);
            let _ = std::fs::remove_file(&get_pip_path);
            if !ok_gp {
                return Err("Failed installing pip into portable Python.".into());
            }
        }

        report("First-run setup: installing MetaTrader5 package…".into());
        let ep = embed_py.clone();
        let ok_mt5 = tokio::task::spawn_blocking(move || {
            run_hidden(
                &ep,
                &[
                    "-m",
                    "pip",
                    "install",
                    "--disable-pip-version-check",
                    "--no-warn-script-location",
                    "--quiet",
                    "MetaTrader5",
                ],
            )
        })
        .await
        .unwrap_or(false);

        if ok_mt5 && Self::probe_python_has_mt5(&embed_py) {
            *self.python_path.lock() = Some(embed_py.clone());
            Ok(embed_py)
        } else {
            Err("Automatic MetaTrader5 setup failed. Check your internet connection and restart Aurum.".into())
        }
    }

    fn spawn_proc(&self) -> Result<BridgeProc, String> {
        if self.disabled {
            return Err("bridge disabled (demo mode)".into());
        }
        let script = Self::ensure_bridge_script()?;
        let py = {
            let mut cached = self.python_path.lock();
            if cached.is_none() {
                *cached = Self::find_python_with_mt5();
            }
            cached.clone()
        }
        .ok_or_else(|| {
            "Python with MetaTrader5 package not found. Install MetaTrader5 (`pip install MetaTrader5`)."
                .to_string()
        })?;

        let sym = self.symbol();
        let max_order = *self.max_order_lots.lock();
        let max_batch = *self.max_batch_lots.lock();
        let mut cmd = Command::new(&py);
        cmd.args([script.to_string_lossy().as_ref(), &sym])
            .env("AURUM_SESSION_TOKEN", &self.session_token)
            .env("AURUM_MAX_ORDER_LOTS", format!("{max_order}"))
            .env("AURUM_MAX_BATCH_LOTS", format!("{max_batch}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start MT5 bridge: {e}"))?;

        #[cfg(windows)]
        let job_handle = attach_kill_on_close_job(&child);

        let stdin = child.stdin.take().ok_or("No stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("No stdout")?);
        Ok(BridgeProc {
            child,
            stdin,
            stdout,
            #[cfg(windows)]
            job_handle,
        })
    }

    pub fn call(&self, cmd: &str, mut args: Value) -> Result<Value, String> {
        if self.disabled {
            return Err(format!("bridge disabled (demo mode): {cmd} refused"));
        }
        if let Some(obj) = args.as_object_mut() {
            if !obj.contains_key("symbol") {
                obj.insert("symbol".into(), json!(self.symbol()));
            }
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let trading = TRADE_CMDS.contains(&cmd);
        let payload = if trading {
            json!({ "id": id, "cmd": cmd, "token": self.session_token, "args": args })
        } else {
            json!({ "id": id, "cmd": cmd, "args": args })
        };
        let line_out = format!("{}\n", payload);

        let _turn = trading.then(|| self.trade_first.trade());
        if HISTORY_CMDS.contains(&cmd) {
            self.trade_first.yield_to_trades();
        }
        let mut guard = self.proc.lock();
        if guard.is_none() {
            *guard = Some(self.spawn_proc()?);
        }

        let res = Self::exchange(guard.as_mut().unwrap(), &line_out);
        match res {
            Ok(v) => Ok(v),
            Err(first_err) => {
                // One clean restart if the hidden worker exited
                *guard = None;
                if let Ok(new_proc) = self.spawn_proc() {
                    *guard = Some(new_proc);
                    Self::exchange(guard.as_mut().unwrap(), &line_out)
                } else {
                    Err(first_err)
                }
            }
        }
    }

    fn exchange(p: &mut BridgeProc, line_out: &str) -> Result<Value, String> {
        p.stdin
            .write_all(line_out.as_bytes())
            .and_then(|_| p.stdin.flush())
            .map_err(|e| format!("Bridge write failed: {e}"))?;
        let mut resp_line = String::new();
        let n = p
            .stdout
            .read_line(&mut resp_line)
            .map_err(|e| format!("Bridge read failed: {e}"))?;
        if n == 0 {
            return Err("MT5 bridge closed unexpectedly".into());
        }
        let parsed: Value =
            serde_json::from_str(resp_line.trim()).map_err(|e| format!("Bad bridge JSON: {e}"))?;
        if parsed.get("ok").and_then(|v| v.as_bool()) == Some(true) {
            Ok(parsed.get("data").cloned().unwrap_or(Value::Null))
        } else {
            Err(parsed
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown MT5 error")
                .to_string())
        }
    }

    pub fn fetch_desk(&self, day_start_utc: i64) -> Result<DeskPayload, String> {
        let val = self.call("desk", json!({ "day_start_utc": day_start_utc }))?;
        let desk: DeskPayload = serde_json::from_value(val).map_err(|e| e.to_string())?;
        if desk.connected {
            self.server_offset
                .store(desk.server_offset, Ordering::Relaxed);
        }
        Ok(desk)
    }

    pub fn poll_tick(&self) -> Option<Tick> {
        let now_ms = chrono::Utc::now().timestamp_millis();
        // If AurumTickPush pushed within the last 1.5s, return that directly without IPC!
        if now_ms - self.last_push_ms.load(Ordering::Relaxed) < 1500 {
            return self.latest_tick.lock().clone();
        }
        let val = self.call("tick", json!({})).ok()?;
        if let Some(off) = val.get("server_offset").and_then(|v| v.as_i64()) {
            self.server_offset.store(off, Ordering::Relaxed);
        }
        let tick_val = val.get("tick")?;
        if tick_val.is_null() {
            return None;
        }
        let tick: Tick = serde_json::from_value(tick_val.clone()).ok()?;
        *self.latest_tick.lock() = Some(tick.clone());
        Some(tick)
    }

    /// Bars of `tf` opening in `from..=to` (UTC seconds), oldest first, through the bridge
    /// `rates` command (`copy_rates_range`), with the symbol the terminal served.
    pub fn fetch_rates_range(&self, tf: &str, from: i64, to: i64) -> Result<Rates, String> {
        parse_rates(&self.call("rates", json!({ "tf": tf, "start_utc": from, "end_utc": to }))?)
    }

    pub fn fetch_tick_flow(&self) -> Option<TickFlow> {
        let val = self
            .call("tick_flow", json!({ "window_s": 300, "baseline_s": 3600 }))
            .ok()?;
        let flow_val = val.get("flow")?;
        if flow_val.is_null() {
            return None;
        }
        serde_json::from_value(flow_val.clone()).ok()
    }

    pub fn fetch_history(&self, from_utc: i64) -> Result<Vec<ClosedTrade>, String> {
        let val = self.call("history", json!({ "from_utc": from_utc }))?;
        let arr = val
            .get("trades")
            .cloned()
            .unwrap_or_else(|| Value::Array(vec![]));
        serde_json::from_value(arr).map_err(|e| e.to_string())
    }

    pub fn place_orders(
        &self,
        side: &str,
        volume: f64,
        profit: Option<f64>,
        loss: Option<f64>,
        count: usize,
        max_order_lots: f64,
        max_batch_lots: f64,
    ) -> Result<PlaceOrdersResult, String> {
        let val = self.call(
            "place_orders",
            json!({
                "side": side,
                "volume": volume,
                "profit": profit,
                "loss": loss,
                "count": count,
                "max_order_lots": positive_finite(max_order_lots, 2.0),
                "max_batch_lots": positive_finite(max_batch_lots, 5.0)
            }),
        )?;
        serde_json::from_value(val).map_err(|e| e.to_string())
    }

    pub fn modify_sltp(&self, ticket: i64, sl: Option<f64>, tp: Option<f64>) -> Result<Value, String> {
        self.call(
            "modify_sltp",
            json!({ "ticket": ticket, "sl": sl, "tp": tp }),
        )
    }

    pub fn close_trades(&self, tickets: &[i64]) -> Result<CloseTradesResult, String> {
        let val = self.call("close_trades", json!({ "tickets": tickets }))?;
        serde_json::from_value(val).map_err(|e| e.to_string())
    }

    /// Parse and accept one pushed tick line (`symbol|msc|bid|ask`). Returns true ONLY on a valid tick.
    pub fn take_push_line(&self, line: &str) -> bool {
        let trimmed = line.trim().trim_matches('\0').trim();
        let parts: Vec<&str> = trimmed.split('|').collect();
        if parts.len() != 4 || parts[0] != self.symbol() {
            return false;
        }
        let (Ok(msc), Ok(bid), Ok(ask)) = (
            parts[1].parse::<i64>(),
            parts[2].parse::<f64>(),
            parts[3].parse::<f64>(),
        ) else {
            return false;
        };
        if !(bid.is_finite() && ask.is_finite() && bid > 0.0 && ask > 0.0) {
            return false;
        }
        let off = self.server_offset.load(Ordering::Relaxed);
        let tick = Tick {
            symbol: parts[0].to_string(),
            time_utc: (msc / 1000) - off,
            time_msc_utc: msc - off * 1000,
            bid,
            ask,
        };
        *self.latest_tick.lock() = Some(tick);
        self.last_push_ms
            .store(chrono::Utc::now().timestamp_millis(), Ordering::Relaxed);
        true
    }

    /// Hardened client handler: bounded 64 KB buffer, strict first-line & idle timeouts where ONLY
    /// valid accepted tick lines reset the timer (bare newlines or junk cannot hold the connection).
    pub async fn handle_push_client(
        self: Arc<Self>,
        mut stream: TcpStream,
        first_line_timeout: Duration,
        idle_timeout: Duration,
    ) {
        let _ = stream.set_nodelay(true);
        let mut buf: Vec<u8> = Vec::with_capacity(512);
        let mut chunk = [0u8; 4096];
        let mut last_tick = tokio::time::Instant::now();
        let mut seen_tick = false;

        loop {
            let limit = if seen_tick { idle_timeout } else { first_line_timeout };
            let Some(remaining) = limit.checked_sub(last_tick.elapsed()) else {
                break;
            };
            let wait = remaining.min(Duration::from_secs(1));
            match tokio::time::timeout(wait, stream.read(&mut chunk)).await {
                Err(_) => continue,
                Ok(Ok(0)) => break,
                Ok(Err(_)) => break,
                Ok(Ok(n)) => {
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                        let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&line_bytes);
                        if self.take_push_line(&line) {
                            last_tick = tokio::time::Instant::now();
                            seen_tick = true;
                        }
                    }
                    if buf.len() > MAX_PUSH_BUF_BYTES {
                        // Oversized line with no newline -> drop abusive client immediately
                        break;
                    }
                }
            }
        }
    }

    /// Background TCP server receiving 1ms pushed ticks from AurumTickPush.mq5.
    pub async fn run_tick_push_listener(self: Arc<Self>) {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", TICK_PUSH_PORT)).await else {
            return;
        };
        let sem = Arc::new(Semaphore::new(MAX_PUSH_CLIENTS));
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let Ok(permit) = sem.clone().try_acquire_owned() else {
                drop(stream);
                continue;
            };
            let me = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                me.handle_push_client(
                    stream,
                    Duration::from_secs(PUSH_FIRST_LINE_SECS),
                    Duration::from_secs(PUSH_IDLE_SECS),
                )
                .await;
            });
        }
    }
}

#[cfg(windows)]
fn attach_kill_on_close_job(child: &Child) -> isize {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        AssignProcessToJobObject(job, child.as_raw_handle() as _);
        job as isize
    }
}

pub fn is_mt5_running() -> bool {
    let mut cmd = Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq terminal64.exe", "/NH"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("terminal64.exe"))
        .unwrap_or(false)
}

/// Gracefully closes MetaTrader 5 terminal64.exe (used by "Done for Today" when opted in).
pub fn close_mt5_terminal() -> bool {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/IM", "terminal64.exe"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Runs a subprocess completely hidden (CREATE_NO_WINDOW) and returns whether exit status == 0.
fn run_hidden(exe: &Path, args: &[&str]) -> bool {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Launches MetaTrader 5 terminal64.exe detached (outside Aurum's Job Object).
/// Discovers broker-branded MT5 folders from AppData `origin.txt` as well as standard paths.
pub fn launch_mt5_terminal() -> bool {
    if is_mt5_running() {
        return true;
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(roaming) = dirs::config_dir() {
        let term_root = roaming.join("MetaQuotes").join("Terminal");
        if let Ok(entries) = std::fs::read_dir(&term_root) {
            for entry in entries.flatten() {
                let origin_file = entry.path().join("origin.txt");
                if origin_file.is_file() {
                    if let Some(origin) = read_utf16_or_utf8(&origin_file) {
                        let clean = origin.trim().trim_matches('\0');
                        if !clean.is_empty() {
                            candidates.push(PathBuf::from(clean).join("terminal64.exe"));
                        }
                    }
                }
            }
        }
    }
    candidates.push(PathBuf::from(r"C:\Program Files\MetaTrader 5\terminal64.exe"));
    candidates.push(PathBuf::from(r"C:\Program Files\MetaTrader 5 EXNESS\terminal64.exe"));
    candidates.push(PathBuf::from(r"C:\Program Files (x86)\MetaTrader 5\terminal64.exe"));

    let Some(exe) = candidates.into_iter().find(|p| p.is_file()) else {
        return false;
    };
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        cmd.creation_flags(0x00000008 | 0x00000200);
    }
    cmd.spawn().is_ok()
}

/// Copies and compiles AurumCalendar + AurumTickPush into MT5 and registers them when MT5 is closed.
pub fn install_mt5_services(symbol: &str) -> String {
    let Some(roaming) = dirs::config_dir() else {
        return "MetaTrader AppData folder not found.".into();
    };
    let term_root = roaming.join("MetaQuotes").join("Terminal");
    let Ok(entries) = std::fs::read_dir(&term_root) else {
        return "No MetaTrader 5 data folder found.".into();
    };
    let running = is_mt5_running();
    let mut installed_any = false;
    let mut needs_restart = false;

    for entry in entries.flatten() {
        let data = entry.path();
        let origin_file = data.join("origin.txt");
        if !origin_file.is_file() || !data.join("MQL5").is_dir() {
            continue;
        }
        let services = data.join("MQL5").join("Services");
        let _ = std::fs::create_dir_all(&services);

        let origin = read_utf16_or_utf8(&origin_file)
            .unwrap_or_default()
            .trim()
            .trim_matches('\0')
            .to_string();
        let editor = PathBuf::from(&origin).join("metaeditor64.exe");

        for (name, src) in [
            ("AurumCalendar.mq5", CALENDAR_MQ5),
            ("AurumTickPush.mq5", TICK_PUSH_MQ5),
        ] {
            let dest = services.join(name);
            let same = std::fs::read_to_string(&dest)
                .map(|s| s.trim() == src.trim())
                .unwrap_or(false);
            if !same {
                let _ = std::fs::write(&dest, src);
            }
            let ex5 = dest.with_extension("ex5");
            if editor.is_file() && (!same || !ex5.is_file()) {
                let mut cmd = Command::new(&editor);
                cmd.args([format!("/compile:{}", dest.display()), "/log".into()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.status();
            }
        }

        let ini = data.join("config").join("services.ini");
        let current = read_utf16_or_utf8(&ini).unwrap_or_default();
        let lines: std::collections::HashSet<String> =
            current.lines().map(|l| l.trim().to_string()).collect();
        let has_cal = lines.contains("name=AurumCalendar");
        let has_tick = lines.contains("name=AurumTickPush")
            && lines.contains(&format!("InpSymbol={symbol}"));

        if has_cal && has_tick {
            installed_any = true;
            continue;
        }
        if running {
            needs_restart = true;
            continue;
        }

        let mut updated = current.trim_end().to_string();
        if !has_cal {
            if !updated.is_empty() {
                updated.push_str("\r\n");
            }
            updated.push_str(
                "<service>\r\nname=AurumCalendar\r\npath=Services\\AurumCalendar.ex5\r\nexpertmode=1\r\nenabled=1\r\n<inputs>\r\nInpCurrencies=USD,EUR,CNY,GBP,JPY\r\nInpMinImportance=1\r\nInpHistoryDays=730\r\nInpAheadDays=14\r\nInpIntervalSec=300\r\nInpFileName=aurum_calendar.json\r\n</inputs>\r\n</service>\r\n",
            );
        }
        if !has_tick {
            updated = strip_service_block(&updated, "AurumTickPush");
            if !updated.is_empty() {
                updated.push_str("\r\n");
            }
            updated.push_str(&format!(
                "<service>\r\nname=AurumTickPush\r\npath=Services\\AurumTickPush.ex5\r\nexpertmode=1\r\nenabled=1\r\n<inputs>\r\nInpSymbol={symbol}\r\nInpHost=127.0.0.1\r\nInpPort={TICK_PUSH_PORT}\r\n</inputs>\r\n</service>\r\n"
            ));
        }
        let _ = write_utf16le(&ini, &updated);

        // Ensure 127.0.0.1 is allowed for SocketConnect in common.ini when MT5 is closed
        let common_ini = data.join("config").join("common.ini");
        if let Some(mut common_txt) = read_utf16_or_utf8(&common_ini) {
            let mut changed = false;
            if common_txt.contains("Services=0") {
                common_txt = common_txt.replace("Services=0", "Services=4294967295");
                changed = true;
            }
            if common_txt.contains("WebRequest=0") {
                common_txt = common_txt.replace("WebRequest=0", "WebRequest=1");
                changed = true;
            }
            if !common_txt.contains("127.0.0.1") {
                if common_txt.contains("WebRequestUrl=") {
                    common_txt = common_txt.replacen(
                        "WebRequestUrl=",
                        "WebRequestUrl=127.0.0.1,",
                        1,
                    );
                    changed = true;
                }
            }
            if changed {
                let _ = write_utf16le(&common_ini, &common_txt);
            }
        }
        installed_any = true;
    }

    if needs_restart {
        "MT5 is open: close MetaTrader 5 once and click Install Services in Settings to activate 1ms tick push.".into()
    } else if installed_any {
        "AurumCalendar and AurumTickPush (1ms) services installed and enabled.".into()
    } else {
        "No MetaTrader 5 terminal updated.".into()
    }
}

fn read_utf16_or_utf8(path: &Path) -> Option<String> {
    let raw = std::fs::read(path).ok()?;
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&u16s).ok()
    } else {
        String::from_utf8(raw).ok().map(|s| s.trim_start_matches('\u{feff}').to_string())
    }
}

fn write_utf16le(path: &Path, text: &str) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(path, bytes)
}

fn strip_service_block(text: &str, name: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut skipping = false;
    let mut depth = 0i32;
    for line in text.lines() {
        let s = line.trim();
        if !skipping && s == "<service>" {
            out.push(line);
            continue;
        }
        if !skipping && s == format!("name={name}") {
            while let Some(prev) = out.last() {
                let ps = prev.trim();
                out.pop();
                if ps == "<service>" {
                    break;
                }
            }
            skipping = true;
            depth = 1;
            continue;
        }
        if skipping {
            if s == "<service>" || s == "<inputs>" {
                depth += 1;
            } else if s == "</service>" || s == "</inputs>" {
                depth -= 1;
                if s == "</service>" && depth <= 0 {
                    skipping = false;
                }
            }
            continue;
        }
        out.push(line);
    }
    out.join("\r\n")
}

/// The `rates` reply: `{"connected": true, "symbol": .., "rows": [[time, o, h, l, c, tick_volume,
/// spread], ..]}`. Anything else is an error: an empty history must come from a connected
/// terminal that says which symbol it served.
fn parse_rates(val: &Value) -> Result<Rates, String> {
    if val.get("connected").and_then(Value::as_bool) != Some(true) {
        return Err("MetaTrader 5 is not connected".into());
    }
    let symbol = val.get("symbol").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("rates reply without a symbol")?;
    let rows = val.get("rows").and_then(Value::as_array).ok_or("rates reply without rows")?;
    let bad = || "malformed rates row".to_string();
    let rows = rows
        .iter()
        .map(|r| {
            let a = r.as_array().filter(|a| a.len() >= 7).ok_or_else(bad)?;
            let int = |i: usize| a[i].as_i64().ok_or_else(bad);
            let num = |i: usize| a[i].as_f64().ok_or_else(bad);
            Ok(Candle {
                time: int(0)?,
                open: num(1)?,
                high: num(2)?,
                low: num(3)?,
                close: num(4)?,
                tick_volume: int(5)?,
                spread: int(6)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Rates { symbol: symbol.to_string(), rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn a_history_call_waits_while_a_trade_wants_the_bridge() {
        let gate = Arc::new(TradeFirst::default());
        let turn = gate.trade();
        let (tx, rx) = std::sync::mpsc::channel();
        let history = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                gate.yield_to_trades();
                tx.send(()).unwrap();
            })
        };
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "the history chunk went first");
        drop(turn);
        rx.recv_timeout(Duration::from_secs(2)).expect("the history chunk goes on once the trade is done");
        history.join().unwrap();
        // With no trade waiting, history does not wait at all.
        let t0 = std::time::Instant::now();
        gate.yield_to_trades();
        assert!(t0.elapsed() < Duration::from_millis(5));
    }

    #[test]
    fn a_rates_reply_counts_only_when_a_connected_terminal_says_which_symbol_it_served() {
        // An old bridge's "not connected" answer is not an empty history.
        assert!(parse_rates(&json!({ "connected": false, "rows": [] })).is_err());
        assert!(parse_rates(&json!({ "connected": true, "rows": [] })).is_err(), "no symbol");
        assert!(parse_rates(&json!({ "connected": true, "symbol": "XAUUSD247" })).is_err(), "no rows");
        assert!(parse_rates(&json!(null)).is_err());
        let empty = parse_rates(&json!({ "connected": true, "symbol": "XAUUSD247", "rows": [] })).unwrap();
        assert_eq!(empty, Rates { symbol: "XAUUSD247".into(), rows: vec![] });
        let one = parse_rates(&json!({
            "connected": true, "symbol": "XAUUSD", "rows": [[1_796_800_020, 1.0, 2.0, 0.5, 1.5, 9, 14]]
        }))
        .unwrap();
        assert_eq!(one.symbol, "XAUUSD");
        assert_eq!(one.rows, vec![Candle { time: 1_796_800_020, open: 1.0, high: 2.0, low: 0.5, close: 1.5, tick_volume: 9, spread: 14 }]);
        // A malformed row is an error, not a bar at time 0.
        assert!(parse_rates(&json!({ "connected": true, "symbol": "X", "rows": [["x", 1, 2, 3, 4, 5, 6]] })).is_err());
        assert!(parse_rates(&json!({ "connected": true, "symbol": "X", "rows": [[1, 2, 3]] })).is_err());
    }

    #[test]
    fn session_token_is_unique_64_hex_chars() {
        let a = generate_session_token();
        let b = generate_session_token();
        assert_eq!(a.len(), 64);
        assert_eq!(b.len(), 64);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn tick_push_drops_newline_keepalive_and_oversized_payloads() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let bridge = Mt5Bridge::new("XAUUSD247".into(), 2.0, 5.0);

            // 1. Bare newline keep-alives must NOT reset the first-line timeout!
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let br = bridge.clone();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                br.handle_push_client(
                    stream,
                    Duration::from_millis(250),
                    Duration::from_secs(5),
                )
                .await;
            });
            let mut client = TcpStream::connect(addr).await.unwrap();
            for _ in 0..8 {
                let _ = client.write_all(b"\n").await;
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            tokio::time::timeout(Duration::from_secs(2), server)
                .await
                .expect("Server must drop newline keep-alive client promptly")
                .unwrap();
            assert!(bridge.latest_tick.lock().is_none());

            // 2. >64 KB without newline must drop immediately!
            let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr2 = listener2.local_addr().unwrap();
            let br2 = bridge.clone();
            let server2 = tokio::spawn(async move {
                let (stream, _) = listener2.accept().await.unwrap();
                br2.handle_push_client(
                    stream,
                    Duration::from_secs(5),
                    Duration::from_secs(5),
                )
                .await;
            });
            let mut client2 = TcpStream::connect(addr2).await.unwrap();
            let junk = vec![b'A'; MAX_PUSH_BUF_BYTES + 2048];
            let _ = client2.write_all(&junk).await;
            tokio::time::timeout(Duration::from_secs(2), server2)
                .await
                .expect("Server must drop >64KB non-newline payload")
                .unwrap();

            // 3. Valid tick line publishes immediately!
            assert!(bridge.take_push_line("XAUUSD247|1796700000500|3778.10|3778.30\n"));
            assert!(!bridge.take_push_line("XAUUSD247|1796700000500|NaN|3778.30\n"));
            assert!(!bridge.take_push_line("XAUUSD247|1796700000500|-1|3778.30\n"));
            assert!(!bridge.take_push_line("EURUSD|1796700000500|1.10|1.11\n"));
            let tk = bridge.latest_tick.lock().clone().unwrap();
            assert!((tk.bid - 3778.10).abs() < 1e-6);
            assert!((tk.ask - 3778.30).abs() < 1e-6);
        });
    }
}

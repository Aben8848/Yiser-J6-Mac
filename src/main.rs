use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_char;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::raw::{c_int, c_uchar, c_void};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod ui;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFSetRef = *const c_void;
type IOHIDManagerRef = *mut c_void;
type IOHIDDeviceRef = *mut c_void;
type IOHIDReportType = u32;
type CGEventRef = *mut c_void;
type CGEventSourceRef = *mut c_void;
type CGKeyCode = u16;
type CGEventFlags = u64;

type IOHIDDeviceCallback =
    extern "C" fn(context: *mut c_void, result: c_int, sender: *mut c_void, device: IOHIDDeviceRef);

type IOHIDReportCallback = extern "C" fn(
    context: *mut c_void,
    result: c_int,
    sender: *mut c_void,
    report_type: IOHIDReportType,
    report_id: u32,
    report: *mut c_uchar,
    report_length: isize,
);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        c_string: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetCString(
        string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFRelease(cf: CFTypeRef);
    fn CFSetGetCount(set: CFSetRef) -> isize;
    fn CFSetGetValues(set: CFSetRef, values: *mut *const c_void);
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRunInMode(
        mode: CFStringRef,
        seconds: f64,
        return_after_source_handled: bool,
    ) -> i32;

    static kCFRunLoopDefaultMode: CFStringRef;
    static kCFBooleanTrue: CFTypeRef;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDManagerCreate(allocator: *const c_void, options: u32) -> IOHIDManagerRef;
    fn IOHIDManagerSetDeviceMatching(manager: IOHIDManagerRef, matching: CFDictionaryRef);
    fn IOHIDManagerRegisterDeviceMatchingCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    fn IOHIDManagerRegisterDeviceRemovalCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    fn IOHIDManagerScheduleWithRunLoop(
        manager: IOHIDManagerRef,
        run_loop: *mut c_void,
        mode: CFStringRef,
    );
    fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: u32) -> c_int;
    fn IOHIDManagerCopyDevices(manager: IOHIDManagerRef) -> CFSetRef;
    fn IOHIDDeviceOpen(device: IOHIDDeviceRef, options: u32) -> c_int;
    fn IOHIDDeviceRegisterInputReportCallback(
        device: IOHIDDeviceRef,
        report: *mut u8,
        report_length: isize,
        callback: IOHIDReportCallback,
        context: *mut c_void,
    );
    fn IOHIDDeviceGetProperty(device: IOHIDDeviceRef, key: CFStringRef) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: CGKeyCode,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
    fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
}

#[link(name = "System", kind = "dylib")]
extern "C" {
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
    fn _exit(status: c_int) -> !;
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn localtime_r(timep: *const i64, result: *mut CTm) -> *mut CTm;
    fn strftime(
        buffer: *mut c_char,
        max_size: usize,
        format: *const c_char,
        time_ptr: *const CTm,
    ) -> usize;
}

#[repr(C)]
struct CTm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: i64,
    tm_zone: *const c_char,
}

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);
static HID_OPENED: AtomicBool = AtomicBool::new(false);
static SINGLE_INSTANCE_LOCK: OnceLock<fs::File> = OnceLock::new();

const LOCK_EX: c_int = 2;
const LOCK_NB: c_int = 4;

#[derive(Clone, Debug)]
pub(crate) struct Action {
    pub(crate) key: String,
    pub(crate) enabled: bool,
}

impl Action {
    pub(crate) fn new(key: &str) -> Self {
        Self {
            key: key.to_string(),
            enabled: true,
        }
    }

    pub(crate) fn disabled() -> Self {
        Self {
            key: String::new(),
            enabled: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub(crate) up: Action,
    pub(crate) up_double: Action,
    pub(crate) down: Action,
    pub(crate) down_double: Action,
    pub(crate) left: Action,
    pub(crate) left_double: Action,
    pub(crate) right: Action,
    pub(crate) right_double: Action,
    pub(crate) center: Action,
    pub(crate) center_double: Action,
    pub(crate) power: Action,
    pub(crate) power_double: Action,
    pub(crate) key2: Action,
    pub(crate) key2_double: Action,
    pub(crate) enabled: bool,
    pub(crate) debug: bool,
    pub(crate) menu_bar_icon: bool,
    pub(crate) dry_run: bool,
}

impl Config {
    fn default(dry_run: bool) -> Self {
        let disabled = Action::disabled;
        Self {
            up: Action::new("up"),
            up_double: disabled(),
            down: Action::new("down"),
            down_double: disabled(),
            left: Action::new("left"),
            left_double: disabled(),
            right: Action::new("right"),
            right_double: disabled(),
            center: Action::new("space"),
            center_double: disabled(),
            power: disabled(),
            power_double: disabled(),
            key2: Action::new("cmd+shift+5"),
            key2_double: disabled(),
            enabled: true,
            debug: false,
            menu_bar_icon: false,
            dry_run,
        }
    }
}

struct Logger {
    path: PathBuf,
    file: Option<Mutex<std::fs::File>>,
    writes: AtomicU64,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

fn logger() -> &'static Logger {
    LOGGER.get_or_init(|| {
        let path = log_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
            .map(Mutex::new);
        Logger {
            path,
            file,
            writes: AtomicU64::new(0),
        }
    })
}

impl Logger {
    fn log(&self, message: &str) {
        let line = format!("[{}] {message}\n", timestamp());

        let Some(file) = &self.file else {
            return;
        };

        let mut guard = file.lock().unwrap_or_else(|poison| poison.into_inner());
        let _ = guard.write_all(line.as_bytes());
        let count = self.writes.fetch_add(1, Ordering::Relaxed);

        if count > 0 && count % 500 == 499 {
            let should_rotate = guard
                .metadata()
                .map(|metadata| metadata.len() > 2_000_000)
                .unwrap_or(false);
            if should_rotate {
                drop(guard);
                let old_path = self.path.with_file_name("YiserJ6Bridge.log.old");
                let _ = fs::rename(&self.path, &old_path);
                if let Ok(new_file) = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.path)
                {
                    *file.lock().unwrap_or_else(|poison| poison.into_inner()) = new_file;
                }
            }
        }
    }
}

pub(crate) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn acquire_single_instance() -> bool {
    let dir = home_dir().join("Library/Application Support/YiserJ6Bridge");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("bridge.lock");

    let Ok(file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
    else {
        return false;
    };

    let locked = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0;
    if locked {
        let _ = SINGLE_INSTANCE_LOCK.set(file);
    }
    locked
}

fn config_path() -> PathBuf {
    home_dir().join("Library/Application Support/YiserJ6Bridge/config.conf")
}

fn log_path() -> PathBuf {
    home_dir().join("Library/Logs/YiserJ6Bridge.log")
}

fn request_accessibility_permission() -> bool {
    unsafe {
        let prompt_key = CFStringCreateWithCString(
            std::ptr::null(),
            b"AXTrustedCheckOptionPrompt\0".as_ptr() as *const c_char,
            0x0800_0100, // kCFStringEncodingUTF8
        );
        let prompt_value = kCFBooleanTrue;
        let options = CFDictionaryCreate(
            std::ptr::null(),
            &prompt_key as *const CFStringRef as *const *const c_void,
            &prompt_value as *const CFTypeRef as *const *const c_void,
            1,
            std::ptr::null(),
            std::ptr::null(),
        );
        let trusted = AXIsProcessTrustedWithOptions(options);
        CFRelease(options as CFTypeRef);
        CFRelease(prompt_key as CFTypeRef);
        trusted
    }
}

pub(crate) fn timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let mut tm: CTm = unsafe { std::mem::zeroed() };
    unsafe {
        localtime_r(&seconds, &mut tm);
        let mut buffer = [0u8; 32];
        let format = b"%Y-%m-%d %H:%M:%S\0";
        let length = strftime(
            buffer.as_mut_ptr() as *mut c_char,
            buffer.len(),
            format.as_ptr() as *const c_char,
            &tm,
        );
        String::from_utf8_lossy(&buffer[..length]).into_owned()
    }
}

const DEFAULT_CONFIG: &str = r#"# Yiser-J6 Mac Bridge configuration
# 动作可写：up/down/left/right/space/return/tab/esc/pageup/pagedown/home/end/delete
# 组合键示例：cmd+shift+5、cmd+option+p、ctrl+alt+left
# 不需要的按键写 none
# *_double 表示双击；power 是左下角电源/1号键，长按仍由设备和系统处理。

up = up
up_double = none
down = down
down_double = none
left = left
left_double = none
right = right
right_double = none
center = space
center_double = none
power = none
power_double = none
key2 = cmd+shift+5
key2_double = none
enabled = true
debug = false
# 常驻位置：false=程序坞图标（低内存）；true=顶部菜单栏图标（会增加约 25-35MB 系统界面内存）
menu_bar_icon = false
"#;

fn normalize_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn parse_action(value: &str) -> Action {
    let value = value.trim().trim_matches('"').trim_matches('\'').trim();
    if value.is_empty()
        || matches!(
            value.to_ascii_lowercase().as_str(),
            "none" | "off" | "false" | "disabled"
        )
    {
        Action::disabled()
    } else {
        Action::new(value)
    }
}

fn config_mtime() -> Option<SystemTime> {
    fs::metadata(config_path())
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn load_config(cli_dry_run: bool) -> Config {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if !path.exists() {
        let _ = fs::write(&path, DEFAULT_CONFIG);
    }

    let mut config = Config::default(cli_dry_run);
    let Ok(text) = fs::read_to_string(&path) else {
        return config;
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match normalize_key(key).as_str() {
            "up" | "upbutton" => config.up = parse_action(value),
            "updouble" | "up_double" => config.up_double = parse_action(value),
            "down" | "downbutton" => config.down = parse_action(value),
            "downdouble" | "down_double" => config.down_double = parse_action(value),
            "left" | "leftbutton" => config.left = parse_action(value),
            "leftdouble" | "left_double" => config.left_double = parse_action(value),
            "right" | "rightbutton" => config.right = parse_action(value),
            "rightdouble" | "right_double" => config.right_double = parse_action(value),
            "center" | "centerbutton" => config.center = parse_action(value),
            "centerdouble" | "center_double" => config.center_double = parse_action(value),
            "power" | "powerbutton" | "key1" | "button1" => config.power = parse_action(value),
            "powerdouble" | "power_double" | "key1double" | "button1double" => {
                config.power_double = parse_action(value)
            }
            "key2" | "key2button" | "button2" => config.key2 = parse_action(value),
            "key2double" | "key2_double" | "button2double" => {
                config.key2_double = parse_action(value)
            }
            "enabled" | "enable" | "running" => config.enabled = parse_bool(value),
            "debug" => config.debug = parse_bool(value),
            "menubaricon" | "menu_bar_icon" | "menubar" => {
                config.menu_bar_icon = parse_bool(value)
            }
            "dryrun" | "dry_run" => config.dry_run = parse_bool(value) || cli_dry_run,
            _ => {}
        }
    }

    config.dry_run |= cli_dry_run;

    if !text.contains("up_double") {
        let _ = save_config(&config);
        logger().log("已将旧版配置迁移为七键单击/双击格式");
    }

    config
}

fn action_to_config(action: &Action) -> String {
    if action.enabled && !action.key.trim().is_empty() {
        action.key.trim().to_string()
    } else {
        "none".to_string()
    }
}

pub(crate) fn save_config(config: &Config) -> std::io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = format!(
        "# Yiser-J6 Mac Bridge configuration\n\
         # 动作可写：up/down/left/right/space/return/tab/esc/pageup/pagedown/home/end/delete\n\
         # 组合键示例：cmd+shift+5、cmd+option+p、ctrl+alt+left\n\
         # 不需要的按键写 none；*_double 为双击动作。\n\n\
         up = {}\n\
         up_double = {}\n\
         down = {}\n\
         down_double = {}\n\
         left = {}\n\
         left_double = {}\n\
         right = {}\n\
         right_double = {}\n\
         center = {}\n\
         center_double = {}\n\
         power = {}\n\
         power_double = {}\n\
         key2 = {}\n\
         key2_double = {}\n\
         enabled = {}\n\
         debug = {}\n\
         menu_bar_icon = {}\n",
        action_to_config(&config.up),
        action_to_config(&config.up_double),
        action_to_config(&config.down),
        action_to_config(&config.down_double),
        action_to_config(&config.left),
        action_to_config(&config.left_double),
        action_to_config(&config.right),
        action_to_config(&config.right_double),
        action_to_config(&config.center),
        action_to_config(&config.center_double),
        action_to_config(&config.power),
        action_to_config(&config.power_double),
        action_to_config(&config.key2),
        action_to_config(&config.key2_double),
        config.enabled,
        config.debug,
        config.menu_bar_icon,
    );
    fs::write(path, text)
}

fn named_key_code(name: &str) -> Option<CGKeyCode> {
    Some(match name {
        "up" | "uparrow" => 126,
        "down" | "downarrow" => 125,
        "left" | "leftarrow" => 123,
        "right" | "rightarrow" => 124,
        "space" | "spacebar" => 49,
        "return" | "enter" => 36,
        "tab" => 48,
        "esc" | "escape" => 53,
        "delete" | "backspace" => 51,
        "forwarddelete" => 117,
        "home" => 115,
        "pageup" | "pgup" => 116,
        "end" => 119,
        "pagedown" | "pgdn" => 121,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

fn character_key_code(character: char) -> Option<CGKeyCode> {
    let code = match character.to_ascii_lowercase() {
        'a' => 0,
        's' => 1,
        'd' => 2,
        'f' => 3,
        'h' => 4,
        'g' => 5,
        'z' => 6,
        'x' => 7,
        'c' => 8,
        'v' => 9,
        'b' => 11,
        'q' => 12,
        'w' => 13,
        'e' => 14,
        'r' => 15,
        'y' => 16,
        't' => 17,
        'o' => 31,
        'u' => 32,
        'i' => 34,
        'p' => 35,
        'l' => 37,
        'j' => 38,
        'k' => 40,
        'n' => 45,
        'm' => 46,
        '0' => 29,
        '1' => 18,
        '2' => 19,
        '3' => 20,
        '4' => 21,
        '5' => 23,
        '6' => 22,
        '7' => 26,
        '8' => 28,
        '9' => 25,
        _ => return None,
    };
    Some(code)
}

pub(crate) fn key_code_to_name(code: CGKeyCode) -> Option<&'static str> {
    Some(match code {
        126 => "up",
        125 => "down",
        123 => "left",
        124 => "right",
        49 => "space",
        36 => "return",
        48 => "tab",
        53 => "esc",
        51 => "delete",
        117 => "forwarddelete",
        115 => "home",
        116 => "pageup",
        119 => "end",
        121 => "pagedown",
        122 => "f1",
        120 => "f2",
        99 => "f3",
        118 => "f4",
        96 => "f5",
        97 => "f6",
        98 => "f7",
        100 => "f8",
        101 => "f9",
        109 => "f10",
        103 => "f11",
        111 => "f12",
        0 => "a",
        1 => "s",
        2 => "d",
        3 => "f",
        4 => "h",
        5 => "g",
        6 => "z",
        7 => "x",
        8 => "c",
        9 => "v",
        11 => "b",
        12 => "q",
        13 => "w",
        14 => "e",
        15 => "r",
        16 => "y",
        17 => "t",
        31 => "o",
        32 => "u",
        34 => "i",
        35 => "p",
        37 => "l",
        38 => "j",
        40 => "k",
        45 => "n",
        46 => "m",
        29 => "0",
        18 => "1",
        19 => "2",
        20 => "3",
        21 => "4",
        23 => "5",
        22 => "6",
        26 => "7",
        28 => "8",
        25 => "9",
        _ => return None,
    })
}

fn parse_key_spec(spec: &str) -> Option<(CGKeyCode, CGEventFlags)> {
    let parts: Vec<&str> = spec
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let base = parts.last()?.to_ascii_lowercase();

    let mut flags: CGEventFlags = 0;
    for modifier in &parts[..parts.len().saturating_sub(1)] {
        match modifier.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "⌘" => flags |= 1 << 20,
            "ctrl" | "control" | "⌃" => flags |= 1 << 18,
            "opt" | "option" | "alt" | "⌥" => flags |= 1 << 19,
            "shift" | "⇧" => flags |= 1 << 17,
            _ => return None,
        }
    }

    let code = named_key_code(&base).or_else(|| {
        if base.chars().count() == 1 {
            base.chars().next().and_then(character_key_code)
        } else {
            None
        }
    })?;
    Some((code, flags))
}

fn send_action(action: &Action, dry_run: bool, permission_warned: &AtomicBool) {
    if !action.enabled {
        return;
    }
    if dry_run {
        logger().log(&format!("[dry-run] would send {}", action.key));
        return;
    }

    if !unsafe { AXIsProcessTrusted() } {
        if !permission_warned.swap(true, Ordering::Relaxed) {
            logger().log("错误：未授予辅助功能权限；请在系统设置中允许 YiserJ6Bridge 后重启。");
        }
        return;
    }

    let Some((key_code, flags)) = parse_key_spec(&action.key) else {
        logger().log(&format!("错误：不支持的按键配置：{}", action.key));
        return;
    };

    unsafe {
        let source = CGEventSourceCreate(1);
        let key_down = CGEventCreateKeyboardEvent(source, key_code, true);
        let key_up = CGEventCreateKeyboardEvent(source, key_code, false);
        if key_down.is_null() || key_up.is_null() {
            logger().log("错误：无法创建键盘事件");
            if !key_down.is_null() {
                CFRelease(key_down as CFTypeRef);
            }
            if !key_up.is_null() {
                CFRelease(key_up as CFTypeRef);
            }
            if !source.is_null() {
                CFRelease(source as CFTypeRef);
            }
            return;
        }

        CGEventSetFlags(key_down, flags);
        CGEventSetFlags(key_up, flags);
        CGEventPost(0, key_down);
        std::thread::sleep(Duration::from_millis(8));
        CGEventPost(0, key_up);

        CFRelease(key_down as CFTypeRef);
        CFRelease(key_up as CFTypeRef);
        if !source.is_null() {
            CFRelease(source as CFTypeRef);
        }
    }

    logger().log(&format!("已发送 {}", action.key));
}

#[derive(Clone)]
struct PendingClick {
    deadline: Instant,
    action: Action,
}

struct DoubleClickManager {
    pending: Mutex<HashMap<usize, PendingClick>>,
    condition: Condvar,
    window: Duration,
    permission_warned: Arc<AtomicBool>,
    dry_run: bool,
}

impl DoubleClickManager {
    fn new(window: Duration, permission_warned: Arc<AtomicBool>, dry_run: bool) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(HashMap::new()),
            condition: Condvar::new(),
            window,
            permission_warned,
            dry_run,
        })
    }

    fn start(self: &Arc<Self>) {
        let manager = Arc::clone(self);
        std::thread::Builder::new()
            .name("yiser-double-click".to_string())
            .spawn(move || manager.run())
            .expect("无法启动双击判定线程");
    }

    fn register(&self, button: usize, single: Action, double: Action) {
        if !double.enabled {
            send_action(&single, self.dry_run, &self.permission_warned);
            return;
        }

        let mut pending = self.pending.lock().unwrap_or_else(|poison| poison.into_inner());
        let now = Instant::now();
        if let Some(previous) = pending.get(&button) {
            if previous.deadline > now {
                pending.remove(&button);
                drop(pending);
                logger().log(&format!("检测到双击 button={button}"));
                send_action(&double, self.dry_run, &self.permission_warned);
                return;
            }
        }

        pending.insert(
            button,
            PendingClick {
                deadline: now + self.window,
                action: single,
            },
        );
        self.condition.notify_one();
    }

    fn run(&self) {
        loop {
            let mut pending = self.pending.lock().unwrap_or_else(|poison| poison.into_inner());
            let now = Instant::now();
            let next_deadline = pending.values().map(|item| item.deadline).min();

            let Some(deadline) = next_deadline else {
                pending = self
                    .condition
                    .wait(pending)
                    .unwrap_or_else(|poison| poison.into_inner());
                continue;
            };

            if deadline > now {
                let timeout = deadline - now;
                let (next, _) = self
                    .condition
                    .wait_timeout(pending, timeout)
                    .unwrap_or_else(|poison| poison.into_inner());
                pending = next;
                continue;
            }

            let expired_keys: Vec<usize> = pending
                .iter()
                .filter(|(_, item)| item.deadline <= now)
                .map(|(key, _)| *key)
                .collect();
            let expired: Vec<Action> = expired_keys
                .into_iter()
                .filter_map(|key| pending.remove(&key).map(|item| item.action))
                .collect();
            drop(pending);

            for action in expired {
                send_action(&action, self.dry_run, &self.permission_warned);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TouchState {
    active: bool,
    start_x: i32,
    start_y: i32,
    last_x: i32,
    last_y: i32,
    start_time: SystemTime,
}

impl Default for TouchState {
    fn default() -> Self {
        Self {
            active: false,
            start_x: 0,
            start_y: 0,
            last_x: 0,
            last_y: 0,
            start_time: SystemTime::UNIX_EPOCH,
        }
    }
}

struct Bridge {
    config: Arc<Mutex<Config>>,
    touch: RefCell<TouchState>,
    report_buffer: RefCell<Vec<u8>>,
    opened_devices: RefCell<HashSet<usize>>,
    power_pressed: RefCell<Option<Instant>>,
    double_click: Arc<DoubleClickManager>,
}

impl Bridge {
    fn new(config: Arc<Mutex<Config>>) -> Self {
        let permission_warned = Arc::new(AtomicBool::new(false));
        let dry_run = config.lock().unwrap().dry_run;
        let double_click = DoubleClickManager::new(
            Duration::from_millis(360),
            permission_warned.clone(),
            dry_run,
        );
        double_click.start();
        Self {
            config,
            touch: RefCell::new(TouchState::default()),
            report_buffer: RefCell::new(vec![0u8; 128]),
            opened_devices: RefCell::new(HashSet::new()),
            power_pressed: RefCell::new(None),
            double_click,
        }
    }

    fn is_yiser_device(device: IOHIDDeviceRef) -> bool {
        unsafe { product_name(device) }
            .as_deref()
            .map(|name| name.eq_ignore_ascii_case("Yiser-J6") || name.contains("Yiser"))
            .unwrap_or(false)
    }

    fn open_device(&self, device: IOHIDDeviceRef) -> bool {
        if !Self::is_yiser_device(device) {
            return true;
        }

        let device_key = device as usize;
        if self.opened_devices.borrow().contains(&device_key) {
            return true;
        }

        let product = unsafe { product_name(device) }.unwrap_or_else(|| "Yiser-J6".to_string());
        let result = unsafe { IOHIDDeviceOpen(device, 0) };
        logger().log(&format!("打开 {product}，result={result}"));
        if result != 0 {
            return false;
        }

        let context = self as *const Bridge as *mut c_void;
        let mut buffer = self.report_buffer.borrow_mut();
        unsafe {
            IOHIDDeviceRegisterInputReportCallback(
                device,
                buffer.as_mut_ptr(),
                buffer.len() as isize,
                input_report_callback,
                context,
            );
        }
        self.opened_devices.borrow_mut().insert(device_key);
        HID_OPENED.store(true, Ordering::Relaxed);
        logger().log(&format!("{product} 输入报告回调已注册"));
        true
    }

    fn enumerate_devices(&self, manager: IOHIDManagerRef) -> bool {
        let devices = unsafe { IOHIDManagerCopyDevices(manager) };
        if devices.is_null() {
            return false;
        }

        let count = unsafe { CFSetGetCount(devices) }.max(0) as usize;
        let mut values = vec![std::ptr::null::<c_void>(); count];
        if count > 0 {
            unsafe { CFSetGetValues(devices, values.as_mut_ptr()) };
        }

        let mut found_yiser = false;
        let mut all_opened = true;
        for value in values {
            let device = value as IOHIDDeviceRef;
            if device.is_null() || !Self::is_yiser_device(device) {
                continue;
            }
            found_yiser = true;
            if !self.open_device(device) {
                all_opened = false;
            }
        }

        unsafe { CFRelease(devices) };

        if found_yiser {
            HID_OPENED.store(all_opened, Ordering::Relaxed);
        }
        found_yiser && all_opened
    }

    fn device_removed(&self, device: IOHIDDeviceRef) {
        self.opened_devices.borrow_mut().remove(&(device as usize));
        HID_OPENED.store(false, Ordering::Relaxed);
    }

    fn handle_report(&self, report_id: u32, report_length: isize, report: *mut c_uchar) {
        if report.is_null() || report_length <= 0 {
            return;
        }
        let data = unsafe { slice::from_raw_parts(report, report_length as usize) };
        let debug = self.config.lock().unwrap().debug;

        if debug {
            let hex = data
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .join(" ");
            logger().log(&format!(
                "debug report id={report_id} len={} {hex}",
                data.len()
            ));
        }

        if report_id == 3 {
            self.handle_power_report(data);
            return;
        }

        if report_id == 1 && data.len() >= 6 {
            self.handle_touch(data);
        }
    }

    fn handle_power_report(&self, data: &[u8]) {
        if data.len() < 4 {
            return;
        }
        let pressed = power_report_pressed(data);
        let mut state = self.power_pressed.borrow_mut();

        if pressed && state.is_none() {
            *state = Some(Instant::now());
            return;
        }

        if !pressed {
            let Some(started_at) = state.take() else {
                return;
            };
            let duration = started_at.elapsed();
            if duration >= Duration::from_millis(600) {
                logger().log(&format!(
                    "电源键长按 {:.2}s，保留设备/系统长按功能，不发送自定义动作",
                    duration.as_secs_f64()
                ));
                return;
            }

            let config = self.config.lock().unwrap().clone();
            logger().log("电源键/1号键短按");
            self.double_click.register(
                5,
                config.power,
                config.power_double,
            );
        }
    }

    fn handle_touch(&self, data: &[u8]) {
        let flags = data[1];
        let tip = flags & 1;
        let x = i32::from(data[2]) | (i32::from(data[3]) << 8);
        let y = i32::from(data[4]) | (i32::from(data[5]) << 8);

        let mut touch = self.touch.borrow_mut();
        if tip == 1 {
            if !touch.active {
                *touch = TouchState {
                    active: true,
                    start_x: x,
                    start_y: y,
                    last_x: x,
                    last_y: y,
                    start_time: SystemTime::now(),
                };
            } else {
                touch.last_x = x;
                touch.last_y = y;
            }
            return;
        }

        if touch.active {
            touch.last_x = x;
            touch.last_y = y;
            let snapshot = *touch;
            touch.active = false;
            drop(touch);
            self.finalize_touch(snapshot);
        }
    }

    fn finalize_touch(&self, touch: TouchState) {
        let dx = touch.last_x - touch.start_x;
        let dy = touch.last_y - touch.start_y;
        let distance = ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt();
        let duration = touch
            .start_time
            .elapsed()
            .map(|elapsed| elapsed.as_secs_f64())
            .unwrap_or(0.0);

        let config = self.config.lock().unwrap().clone();
        if !config.enabled {
            return;
        }

        let (button, single, double, gesture) = if distance >= 120.0 {
            if dy.abs() >= dx.abs() {
                if dy > 0 {
                    (
                        0,
                        config.up,
                        config.up_double,
                        "上键：手指向下滑动（上翻页）",
                    )
                } else {
                    (
                        1,
                        config.down,
                        config.down_double,
                        "下键：手指向上滑动（下翻页）",
                    )
                }
            } else if dx > 0 {
                (
                    2,
                    config.left,
                    config.left_double,
                    "左键：手指向右滑动（左翻页）",
                )
            } else {
                (
                    3,
                    config.right,
                    config.right_double,
                    "右键：手指向左滑动（右翻页）",
                )
            }
        } else {
            // 长按点击保留给设备/系统原生长按功能，避免自定义单击在长按时误触发。
            if duration >= 0.55 {
                logger().log(&format!(
                    "长按点击 {duration:.2}s，保留设备/系统长按功能，不发送自定义动作"
                ));
                return;
            }

            let key2_distance = (((touch.last_x - 420) as f64).powi(2)
                + ((touch.last_y - 850) as f64).powi(2))
            .sqrt();
            if key2_distance <= 180.0 {
                (
                    6,
                    config.key2,
                    config.key2_double,
                    "2号键点击",
                )
            } else {
                (
                    4,
                    config.center,
                    config.center_double,
                    "中间键点击",
                )
            }
        };

        logger().log(&format!(
            "{gesture} dx={dx} dy={dy} dist={distance:.0} dur={duration:.2}s"
        ));
        self.double_click.register(button, single, double);
    }
}

fn power_report_pressed(data: &[u8]) -> bool {
    // Report ID 3 是 Consumer Page 24-bit 位图；Power(0x0030) 是第 20 个用法，
    // 对应位图 bit19。回调缓冲区包含 Report ID，因此位图第 3 字节在 data[3]。
    data.len() >= 4 && (data[3] & 0x08) != 0
}

unsafe fn product_name(device: IOHIDDeviceRef) -> Option<String> {
    let key = CFStringCreateWithCString(
        std::ptr::null(),
        b"Product\0".as_ptr() as *const c_char,
        0x0800_0100,
    );
    if key.is_null() {
        return None;
    }

    let value = IOHIDDeviceGetProperty(device, key);
    let mut buffer = [0u8; 256];
    let ok = if value.is_null() {
        false
    } else {
        CFStringGetCString(
            value,
            buffer.as_mut_ptr() as *mut c_char,
            buffer.len() as isize,
            0x0800_0100,
        )
    };
    CFRelease(key as CFTypeRef);

    if !ok {
        return None;
    }
    let length = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf8_lossy(&buffer[..length]).into_owned())
}

extern "C" fn device_matched(
    context: *mut c_void,
    _result: c_int,
    _sender: *mut c_void,
    device: IOHIDDeviceRef,
) {
    if context.is_null() {
        return;
    }
    let bridge = unsafe { &*(context as *const Bridge) };
    bridge.open_device(device);
}

extern "C" fn device_removed(
    context: *mut c_void,
    _result: c_int,
    _sender: *mut c_void,
    device: IOHIDDeviceRef,
) {
    if !context.is_null() {
        let bridge = unsafe { &*(context as *const Bridge) };
        bridge.device_removed(device);
    }
    logger().log("Yiser-J6 已断开");
}

extern "C" fn input_report_callback(
    context: *mut c_void,
    _result: c_int,
    _sender: *mut c_void,
    _report_type: IOHIDReportType,
    report_id: u32,
    report: *mut c_uchar,
    report_length: isize,
) {
    if context.is_null() {
        return;
    }
    let bridge = unsafe { &*(context as *const Bridge) };
    bridge.handle_report(report_id, report_length, report);
}

extern "C" fn signal_handler(signum: c_int) {
    match signum {
        2 | 15 => {
            SHUTDOWN.store(true, Ordering::SeqCst);
            // UI 主线程可能正停留在 AppKit 事件循环中；信号处理里直接结束进程，
            // 锁文件和文件描述符由内核回收。使用 143（128+SIGTERM）作为退出码，
            // 让 KeepAlive 按“异常退出”策略在 kickstart 后重新拉起。
            unsafe { _exit(143) };
        }
        1 => RELOAD.store(true, Ordering::SeqCst),
        _ => {}
    }
}

fn install_signals() {
    unsafe {
        signal(2, signal_handler);
        signal(15, signal_handler);
        signal(1, signal_handler);
    }
}

fn run_hid(config: Arc<Mutex<Config>>, cli_dry_run: bool) {
    logger().log("Yiser-J6 Rust Bridge HID 线程已启动");

    let bridge = Box::new(Bridge::new(config.clone()));
    let manager = unsafe { IOHIDManagerCreate(std::ptr::null(), 0) };
    if manager.is_null() {
        logger().log("致命错误：无法创建 IOHIDManager");
        return;
    }

    let context = &*bridge as *const Bridge as *mut c_void;
    let run_loop = unsafe { CFRunLoopGetCurrent() };
    let mode = unsafe { kCFRunLoopDefaultMode };

    unsafe {
        let matching = CFDictionaryCreate(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        );
        IOHIDManagerSetDeviceMatching(manager, matching);
        CFRelease(matching as CFTypeRef);
        IOHIDManagerRegisterDeviceMatchingCallback(manager, device_matched, context);
        IOHIDManagerRegisterDeviceRemovalCallback(manager, device_removed, context);
        IOHIDManagerScheduleWithRunLoop(manager, run_loop, mode);

        let mut hid_open_result = IOHIDManagerOpen(manager, 0);
        HID_OPENED.store(false, Ordering::Relaxed);
        logger().log(&format!("HID manager open result={hid_open_result}"));
        if hid_open_result != 0 {
            logger().log("提示：请授予“输入监控”权限；程序会持续重试打开 HID。");
        } else {
            bridge.enumerate_devices(manager);
        }

        install_signals();
        let mut last_config_mtime = config_mtime();
        let mut device_retry_ticks = 0u32;

        loop {
            CFRunLoopRunInMode(mode, 1.0, false);

            if SHUTDOWN.load(Ordering::Relaxed) {
                break;
            }

            let current_mtime = config_mtime();
            if RELOAD.swap(false, Ordering::Relaxed) || current_mtime != last_config_mtime {
                let new_config = load_config(cli_dry_run);
                *bridge.config.lock().unwrap() = new_config;
                last_config_mtime = current_mtime;
                logger().log("配置已重新加载");
            }

            if hid_open_result != 0 {
                hid_open_result = IOHIDManagerOpen(manager, 0);
                if hid_open_result == 0 {
                    logger().log("HID manager 重连成功");
                    bridge.enumerate_devices(manager);
                }
            } else {
                device_retry_ticks = device_retry_ticks.saturating_add(1);
                if !HID_OPENED.load(Ordering::Relaxed) && device_retry_ticks % 3 == 0 {
                    bridge.enumerate_devices(manager);
                }
            }
        }

        CFRelease(manager as CFTypeRef);
    }

    HID_OPENED.store(false, Ordering::Relaxed);
    logger().log("Yiser-J6 Rust Bridge HID 线程已退出");
}

fn cli_option_value(args: &[String], option: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == option)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("yiser-j6-bridge {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if let Some(key_spec) = cli_option_value(&args, "--send-test") {
        let action = Action::new(&key_spec);
        let permission_warned = AtomicBool::new(false);
        send_action(&action, false, &permission_warned);
        return;
    }

    if let Some(path) = cli_option_value(&args, "--export-scheme") {
        let config = load_config(false);
        match ui::export_scheme_to_file(std::path::Path::new(&path), &config) {
            Ok(()) => println!("已导出按键方案：{path}"),
            Err(error) => {
                eprintln!("导出失败：{error}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(path) = cli_option_value(&args, "--import-scheme") {
        let mut config = load_config(false);
        let launch_at_login =
            match ui::import_scheme_from_file(std::path::Path::new(&path), &mut config) {
                Ok(value) => value,
                Err(error) => {
                    eprintln!("导入失败：{error}");
                    std::process::exit(1);
                }
            };
        if let Err(error) = save_config(&config) {
            eprintln!("保存失败：{error}");
            std::process::exit(1);
        }
        if let Some(enabled) = launch_at_login {
            if let Err(error) = ui::set_launch_at_login(enabled) {
                eprintln!("开机启动设置失败：{error}");
            }
        }
        println!("已导入按键方案：{path}");
        return;
    }

    if args.iter().any(|arg| arg == "--headless") {
        let config = Arc::new(Mutex::new(load_config(false)));
        let hid_config = config.clone();
        std::thread::Builder::new()
            .name("yiser-hid".to_string())
            .spawn(move || run_hid(hid_config, false))
            .expect("无法启动 HID 线程");
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }

    let settings_only = args
        .iter()
        .any(|arg| arg == "--settings-window" || arg == "--show-settings");
    if settings_only {
        let config = Arc::new(Mutex::new(load_config(false)));
        ui::run_settings(config);
        return;
    }

    let cli_dry_run = args.iter().any(|arg| arg == "--dry-run");
    if !acquire_single_instance() {
        logger().log("已有一个 YiserJ6Bridge 实例在运行，本次启动退出。");
        return;
    }

    let config = Arc::new(Mutex::new(load_config(cli_dry_run)));
    logger().log("Yiser-J6 Rust Bridge 已启动");
    if !request_accessibility_permission() {
        logger().log("警告：尚未授予辅助功能权限；可读取设备，但不能发送按键。请在系统设置中允许 YiserJ6Bridge 后重启。");
    }

    let hid_config = config.clone();
    std::thread::Builder::new()
        .name("yiser-hid".to_string())
        .spawn(move || run_hid(hid_config, cli_dry_run))
        .expect("无法启动 HID 线程");

    if args.iter().any(|arg| arg == "--dock-agent") {
        ui::run_dock(config);
    } else {
        ui::run(config);
    }
    SHUTDOWN.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod hid_report_tests {
    use super::power_report_pressed;

    #[test]
    fn power_bit_is_bit19_in_report_id_3() {
        assert!(!power_report_pressed(&[3, 0x00, 0x00, 0x00]));
        assert!(power_report_pressed(&[3, 0x00, 0x00, 0x08]));
        assert!(!power_report_pressed(&[3, 0x00, 0x00, 0x04]));
        assert!(!power_report_pressed(&[3, 0x00]));
    }
}

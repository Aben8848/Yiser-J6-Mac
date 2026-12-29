use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSBackingStoreType, NSBox, NSBoxType, NSButton, NSButtonType, NSColor,
    NSControlStateValueOff,
    NSControlStateValueOn, NSFont, NSImage, NSImageView, NSMenu, NSMenuItem, NSOpenPanel,
    NSSavePanel, NSStatusBar, NSStatusItem, NSTextField, NSVariableStatusItemLength, NSView,
    NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSBundle, NSNotification, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSSize, NSString, NSTimer, NSURL,
};
use serde::{Deserialize, Serialize};

extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
}

use crate::{
    home_dir, key_code_to_name, logger, parse_key_spec, save_config, timestamp, Action, Config,
    HID_OPENED, SHUTDOWN,
};

static CONFIG: OnceLock<Arc<Mutex<Config>>> = OnceLock::new();
static SETTINGS_ONLY: AtomicBool = AtomicBool::new(false);

fn ns_str(value: &str) -> Retained<NSString> {
    NSString::from_str(value)
}

thread_local! {
    static UI: RefCell<UiState> = const {
        RefCell::new(UiState {
            window: None,
            status_item: None,
            status_menu: None,
            status_label: None,
            status_menu_item: None,
            launch_menu_item: None,
            shortcut_buttons: [const { None }; 14],
            enabled_switch: None,
            launch_switch: None,
            debug_switch: None,
            menu_mode_switch: None,
        })
    };
    static DELEGATE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
}

struct UiState {
    window: Option<Retained<NSWindow>>,
    status_item: Option<Retained<NSStatusItem>>,
    status_menu: Option<Retained<NSMenu>>,
    status_label: Option<Retained<NSTextField>>,
    status_menu_item: Option<Retained<NSMenuItem>>,
    launch_menu_item: Option<Retained<NSMenuItem>>,
    shortcut_buttons: [Option<Retained<CaptureButton>>; 14],
    enabled_switch: Option<Retained<NSButton>>,
    launch_switch: Option<Retained<NSButton>>,
    debug_switch: Option<Retained<NSButton>>,
    menu_mode_switch: Option<Retained<NSButton>>,
}

#[derive(Serialize, Deserialize)]
struct SchemeFile {
    app: String,
    version: u32,
    exported_at: String,
    mappings: MappingScheme,
    settings: SettingsScheme,
}

#[derive(Serialize, Deserialize, Default)]
struct MappingScheme {
    #[serde(default)]
    up: String,
    #[serde(default)]
    up_double: String,
    #[serde(default)]
    down: String,
    #[serde(default)]
    down_double: String,
    #[serde(default)]
    left: String,
    #[serde(default)]
    left_double: String,
    #[serde(default)]
    right: String,
    #[serde(default)]
    right_double: String,
    #[serde(default)]
    center: String,
    #[serde(default)]
    center_double: String,
    #[serde(default)]
    power: String,
    #[serde(default)]
    power_double: String,
    #[serde(default)]
    key2: String,
    #[serde(default)]
    key2_double: String,
}

#[derive(Serialize, Deserialize, Default)]
struct SettingsScheme {
    enabled: Option<bool>,
    debug: Option<bool>,
    menu_bar_icon: Option<bool>,
    launch_at_login: Option<bool>,
}

impl SchemeFile {
    fn from_config(config: &Config, launch_at_login: bool) -> Self {
        Self {
            app: "Yiser-J6 Bridge".to_string(),
            version: 1,
            exported_at: timestamp(),
            mappings: MappingScheme {
                up: action_value(&config.up),
                up_double: action_value(&config.up_double),
                down: action_value(&config.down),
                down_double: action_value(&config.down_double),
                left: action_value(&config.left),
                left_double: action_value(&config.left_double),
                right: action_value(&config.right),
                right_double: action_value(&config.right_double),
                center: action_value(&config.center),
                center_double: action_value(&config.center_double),
                power: action_value(&config.power),
                power_double: action_value(&config.power_double),
                key2: action_value(&config.key2),
                key2_double: action_value(&config.key2_double),
            },
            settings: SettingsScheme {
                enabled: Some(config.enabled),
                debug: Some(config.debug),
                menu_bar_icon: Some(config.menu_bar_icon),
                launch_at_login: Some(launch_at_login),
            },
        }
    }

    fn apply(&self, config: &mut Config) -> Result<(), String> {
        let values = [
            ("up", &self.mappings.up),
            ("up_double", &self.mappings.up_double),
            ("down", &self.mappings.down),
            ("down_double", &self.mappings.down_double),
            ("left", &self.mappings.left),
            ("left_double", &self.mappings.left_double),
            ("right", &self.mappings.right),
            ("right_double", &self.mappings.right_double),
            ("center", &self.mappings.center),
            ("center_double", &self.mappings.center_double),
            ("power", &self.mappings.power),
            ("power_double", &self.mappings.power_double),
            ("key2", &self.mappings.key2),
            ("key2_double", &self.mappings.key2_double),
        ];

        for (name, value) in values {
            let normalized = value.trim();
            if normalized.is_empty()
                || normalized.eq_ignore_ascii_case("none")
                || normalized.eq_ignore_ascii_case("off")
                || normalized.eq_ignore_ascii_case("disabled")
            {
                continue;
            }
            if parse_key_spec(normalized).is_none() {
                return Err(format!("{name} 的快捷键无效：{normalized}"));
            }
        }

        config.up = parse_action_value(&self.mappings.up);
        config.up_double = parse_action_value(&self.mappings.up_double);
        config.down = parse_action_value(&self.mappings.down);
        config.down_double = parse_action_value(&self.mappings.down_double);
        config.left = parse_action_value(&self.mappings.left);
        config.left_double = parse_action_value(&self.mappings.left_double);
        config.right = parse_action_value(&self.mappings.right);
        config.right_double = parse_action_value(&self.mappings.right_double);
        config.center = parse_action_value(&self.mappings.center);
        config.center_double = parse_action_value(&self.mappings.center_double);
        config.power = parse_action_value(&self.mappings.power);
        config.power_double = parse_action_value(&self.mappings.power_double);
        config.key2 = parse_action_value(&self.mappings.key2);
        config.key2_double = parse_action_value(&self.mappings.key2_double);
        if let Some(enabled) = self.settings.enabled {
            config.enabled = enabled;
        }
        if let Some(debug) = self.settings.debug {
            config.debug = debug;
        }
        if let Some(menu_bar_icon) = self.settings.menu_bar_icon {
            config.menu_bar_icon = menu_bar_icon;
        }
        Ok(())
    }
}

fn action_value(action: &Action) -> String {
    if action.enabled && !action.key.trim().is_empty() {
        action.key.clone()
    } else {
        "none".to_string()
    }
}

fn parse_action_value(value: &str) -> Action {
    let value = value.trim().trim_matches('"').trim_matches('\'');
    if value.is_empty()
        || value.eq_ignore_ascii_case("none")
        || value.eq_ignore_ascii_case("off")
        || value.eq_ignore_ascii_case("disabled")
    {
        Action::disabled()
    } else {
        Action::new(value)
    }
}

pub(crate) fn run(config: Arc<Mutex<Config>>) {
    let menu_bar_icon = config.lock().unwrap().menu_bar_icon;
    let _ = CONFIG.set(config);
    SETTINGS_ONLY.store(false, Ordering::SeqCst);
    let mtm = MainThreadMarker::new().expect("必须在主线程启动 UI");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(if menu_bar_icon {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    });

    let delegate = AppDelegate::new(mtm);
    DELEGATE.with(|slot| *slot.borrow_mut() = Some(delegate.clone()));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    build_main_menu(mtm, &delegate);
    app.run();
}

pub(crate) fn run_dock(config: Arc<Mutex<Config>>) {
    config.lock().unwrap().menu_bar_icon = false;
    run(config);
}

pub(crate) fn run_settings(config: Arc<Mutex<Config>>) {
    let _ = CONFIG.set(config);
    SETTINGS_ONLY.store(true, Ordering::SeqCst);
    let mtm = MainThreadMarker::new().expect("必须在主线程启动设置窗口");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let delegate = AppDelegate::new(mtm);
    DELEGATE.with(|slot| *slot.borrow_mut() = Some(delegate.clone()));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    build_main_menu(mtm, &delegate);
    app.run();
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            if SETTINGS_ONLY.load(Ordering::SeqCst) {
                ensure_settings_window(self.mtm(), self);
                show_settings_window();
            } else {
                build_agent_interface(self.mtm(), self);
            }
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _sender: &NSApplication) -> bool {
            SETTINGS_ONLY.load(Ordering::SeqCst)
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _notification: &NSNotification) -> bool {
            true
        }

        #[unsafe(method(windowDidClose:))]
        fn window_did_close(&self, _notification: &NSNotification) {
            release_settings_window();
        }
    }

    impl AppDelegate {
        #[unsafe(method(openSettings:))]
        fn open_settings_action(&self, _sender: &NSObject) {
            open_settings_process();
        }

        #[unsafe(method(quitApp:))]
        fn quit_app_action(&self, _sender: &NSObject) {
            quit_app();
        }

        #[unsafe(method(toggleEnabled:))]
        fn toggle_enabled_action(&self, _sender: &NSButton) {
            with_config(|config| config.enabled = !config.enabled);
            persist_and_refresh();
        }

        #[unsafe(method(toggleDebug:))]
        fn toggle_debug_action(&self, _sender: &NSButton) {
            with_config(|config| config.debug = !config.debug);
            persist_and_refresh();
        }

        #[unsafe(method(toggleMenuBarIcon:))]
        fn toggle_menu_bar_icon_action(&self, _sender: &NSButton) {
            with_config(|config| config.menu_bar_icon = !config.menu_bar_icon);
            persist_and_refresh();
        }

        #[unsafe(method(toggleLaunchAtLogin:))]
        fn toggle_launch_action(&self, _sender: &NSButton) {
            let enable = !launch_agent_enabled();
            if let Err(error) = set_launch_at_login(enable) {
                show_alert("无法更新开机启动", &error);
            }
            refresh_controls();
        }

        #[unsafe(method(captureClicked:))]
        fn capture_clicked_action(&self, sender: &CaptureButton) {
            begin_capture(sender);
        }

        #[unsafe(method(exportScheme:))]
        fn export_scheme_action(&self, _sender: &NSObject) {
            export_scheme(self.mtm());
        }

        #[unsafe(method(importScheme:))]
        fn import_scheme_action(&self, _sender: &NSObject) {
            import_scheme(self.mtm());
        }

        #[unsafe(method(resetDefaults:))]
        fn reset_defaults_action(&self, _sender: &NSObject) {
            reset_defaults();
        }

        #[unsafe(method(openInputSettings:))]
        fn open_input_settings_action(&self, _sender: &NSObject) {
            open_system_settings("Privacy_ListenEvent");
        }

        #[unsafe(method(openAccessibilitySettings:))]
        fn open_accessibility_settings_action(&self, _sender: &NSObject) {
            open_system_settings("Privacy_Accessibility");
        }

        #[unsafe(method(tickStatus:))]
        fn tick_status_action(&self, _timer: &NSTimer) {
            sync_icon_mode(self.mtm());
            update_status();
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    struct CaptureButton;

    unsafe impl NSObjectProtocol for CaptureButton {}

    impl CaptureButton {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &objc2_app_kit::NSEvent) {
            handle_capture_key(self.tag() as usize, event);
        }
    }
);

impl CaptureButton {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        tag: isize,
        target: &AppDelegate,
    ) -> Retained<Self> {
        let button: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] };
        button.setTitle(ns_string!("点击设置快捷键"));
        button.setBezelStyle(objc2_app_kit::NSBezelStyle::Push);
        button.setTag(tag);
        unsafe {
            button.setTarget(Some(target as &AnyObject));
            button.setAction(Some(sel!(captureClicked:)));
        }
        button
    }
}

fn build_main_menu(mtm: MainThreadMarker, delegate: &AppDelegate) {
    let app = NSApplication::sharedApplication(mtm);
    let main_menu = NSMenu::new(mtm);

    let app_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::new(mtm);
    let quit_item = make_menu_item(mtm, "退出 Yiser-J6 Bridge", sel!(quitApp:), "q", delegate);
    app_menu.addItem(&quit_item);
    app_item.setSubmenu(Some(&app_menu));
    main_menu.addItem(&app_item);
    app.setMainMenu(Some(&main_menu));
}

fn make_menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: objc2::runtime::Sel,
    key_equivalent: &str,
    target: &AppDelegate,
) -> Retained<NSMenuItem> {
    let item: Retained<NSMenuItem> = unsafe {
        msg_send![
            NSMenuItem::alloc(mtm),
            initWithTitle: &*ns_str(title),
            action: Some(action),
            keyEquivalent: &*ns_str(key_equivalent)
        ]
    };
    unsafe { item.setTarget(Some(target as &AnyObject)) };
    item
}

fn load_bundle_image(name: &str, width: f64, height: f64) -> Option<Retained<NSImage>> {
    let path = NSBundle::mainBundle().pathForResource_ofType(
        Some(&ns_str(name)),
        Some(&ns_str("png")),
    )?;
    let image: Option<Retained<NSImage>> = unsafe {
        msg_send![NSImage::alloc(), initWithContentsOfFile: &*path]
    };
    let image = image?;
    unsafe {
        let _: () = msg_send![&image, setCacheMode: 3usize];
    }
    image.setSize(NSSize::new(width, height));
    Some(image)
}

fn build_status_menu(
    mtm: MainThreadMarker,
    delegate: &AppDelegate,
) -> (Retained<NSMenu>, Retained<NSMenuItem>, Retained<NSMenuItem>) {
    let menu = NSMenu::new(mtm);
    let open_item = make_menu_item(mtm, "打开设置…", sel!(openSettings:), ",", delegate);
    menu.addItem(&open_item);

    let status_menu_item = make_menu_item(mtm, "状态：启动中", sel!(tickStatus:), "", delegate);
    status_menu_item.setEnabled(false);
    menu.addItem(&status_menu_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));

    let launch_menu_item = make_menu_item(
        mtm,
        "登录时自动启动",
        sel!(toggleLaunchAtLogin:),
        "",
        delegate,
    );
    launch_menu_item.setState(if launch_agent_enabled() {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    menu.addItem(&launch_menu_item);

    menu.addItem(&NSMenuItem::separatorItem(mtm));

    let quit_item = make_menu_item(mtm, "完全退出", sel!(quitApp:), "q", delegate);
    menu.addItem(&quit_item);
    (menu, status_menu_item, launch_menu_item)
}

fn build_agent_interface(mtm: MainThreadMarker, delegate: &AppDelegate) {
    let (menu, status_menu_item, launch_menu_item) = build_status_menu(mtm, delegate);
    let app = NSApplication::sharedApplication(mtm);
    let _: () = unsafe { msg_send![&app, setDockMenu: &*menu] };

    UI.with(|state| {
        let mut state = state.borrow_mut();
        state.status_menu = Some(menu);
        state.status_menu_item = Some(status_menu_item);
        state.launch_menu_item = Some(launch_menu_item);
    });

    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            2.0,
            delegate,
            sel!(tickStatus:),
            None,
            true,
        )
    };
    let _ = timer;

    sync_icon_mode(mtm);
    update_status();
}

fn sync_icon_mode(mtm: MainThreadMarker) {
    let menu_bar_enabled = CONFIG
        .get()
        .map(|config| config.lock().unwrap().menu_bar_icon)
        .unwrap_or(false);
    let app = NSApplication::sharedApplication(mtm);
    let status_bar = NSStatusBar::systemStatusBar();

    UI.with(|state| {
        let mut state = state.borrow_mut();
        if menu_bar_enabled {
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            if state.status_item.is_none() {
                let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
                if let Some(button) = status_item.button(mtm) {
                    if let Some(image) = load_bundle_image("status-icon", 18.0, 18.0) {
                        image.setTemplate(false);
                        button.setImage(Some(&image));
                    } else if let Some(image) =
                        NSImage::imageWithSystemSymbolName_accessibilityDescription(
                            ns_string!("gamecontroller"),
                            Some(ns_string!("Yiser-J6 Bridge")),
                        )
                    {
                        image.setTemplate(true);
                        button.setImage(Some(&image));
                    }
                    button.setToolTip(Some(ns_string!("Yiser-J6 Bridge")));
                }
                if let Some(menu) = state.status_menu.as_ref() {
                    status_item.setMenu(Some(menu));
                }
                state.status_item = Some(status_item);
            }
        } else {
            app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
            if let Some(status_item) = state.status_item.take() {
                status_bar.removeStatusItem(&status_item);
            }
        }
    });
}

fn ensure_settings_window(mtm: MainThreadMarker, delegate: &AppDelegate) {
    let already_exists = UI.with(|state| state.borrow().window.is_some());
    if already_exists {
        return;
    }

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(720.0, 820.0)),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(ns_string!("Yiser-J6 Bridge"));
    unsafe { window.setReleasedWhenClosed(true) };
    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window.setContentSize(NSSize::new(720.0, 820.0));
    window.center();

    let content = window.contentView().expect("window content view");
    build_window_content(mtm, &content, delegate);

    UI.with(|state| {
        state.borrow_mut().window = Some(window);
    });
    refresh_controls();
    update_status();
}

fn build_window_content(mtm: MainThreadMarker, parent: &NSView, delegate: &AppDelegate) {
    let icon = NSImageView::alloc(mtm);
    let icon: Retained<NSImageView> = unsafe {
        msg_send![icon, initWithFrame: NSRect::new(NSPoint::new(24.0, 744.0), NSSize::new(54.0, 54.0))]
    };
    let app_icon = load_bundle_image("settings-icon", 54.0, 54.0);
    if let Some(image) = app_icon {
        image.setTemplate(false);
        icon.setImage(Some(&image));
    } else if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        ns_string!("gamecontroller.fill"),
        None,
    ) {
        image.setTemplate(true);
        icon.setImage(Some(&image));
        icon.setContentTintColor(Some(&NSColor::systemBlueColor()));
    }
    parent.addSubview(&icon);

    add_label(
        parent,
        "Yiser-J6 Bridge",
        92.0,
        776.0,
        300.0,
        24.0,
        19.0,
        true,
        None,
    );
    let status = add_label(
        parent,
        "正在启动…",
        92.0,
        752.0,
        420.0,
        18.0,
        12.0,
        false,
        Some(&NSColor::secondaryLabelColor()),
    );
    UI.with(|state| state.borrow_mut().status_label = Some(status));

    add_button(
        parent,
        "权限设置",
        586.0,
        754.0,
        110.0,
        28.0,
        sel!(openAccessibilitySettings:),
        delegate,
    );
    add_separator(parent, 24.0, 726.0, 672.0);

    add_label(
        parent,
        "按键映射",
        24.0,
        698.0,
        200.0,
        20.0,
        14.0,
        true,
        None,
    );
    add_label(
        parent,
        "点击按钮后按下新快捷键；Delete 禁用，Esc 取消。双击动作在 360ms 内连续触发。",
        118.0,
        700.0,
        578.0,
        18.0,
        11.0,
        false,
        Some(&NSColor::secondaryLabelColor()),
    );

    add_label(parent, "按键", 24.0, 668.0, 96.0, 16.0, 11.0, true, Some(&NSColor::secondaryLabelColor()));
    add_label(parent, "单击", 128.0, 668.0, 250.0, 16.0, 11.0, true, Some(&NSColor::secondaryLabelColor()));
    add_label(parent, "双击", 390.0, 668.0, 250.0, 16.0, 11.0, true, Some(&NSColor::secondaryLabelColor()));

    let row_labels = [
        "上键 / 上滑",
        "下键 / 下滑",
        "左键 / 左滑",
        "右键 / 右滑",
        "中间键",
        "1号 / 电源键",
        "2号 / 短视频键",
    ];
    for (index, label) in row_labels.iter().enumerate() {
        let y = 632.0 - index as f64 * 42.0;
        add_label(parent, label, 24.0, y + 7.0, 96.0, 20.0, 12.0, false, None);

        for mode in 0..2 {
            let x = if mode == 0 { 128.0 } else { 390.0 };
            let tag = (index * 2 + mode) as isize;
            let button = CaptureButton::new(
                mtm,
                NSRect::new(NSPoint::new(x, y), NSSize::new(250.0, 30.0)),
                tag,
                delegate,
            );
            parent.addSubview(&button);
            UI.with(|state| state.borrow_mut().shortcut_buttons[tag as usize] = Some(button));
        }
    }

    add_separator(parent, 24.0, 344.0, 672.0);
    add_label(
        parent,
        "运行设置",
        24.0,
        318.0,
        200.0,
        20.0,
        14.0,
        true,
        None,
    );

    let enabled_switch = add_toggle_button(parent, 24.0, 280.0, sel!(toggleEnabled:), delegate);
    add_label(
        parent,
        "启用指环按键转换",
        148.0,
        286.0,
        260.0,
        20.0,
        13.0,
        false,
        None,
    );
    UI.with(|state| state.borrow_mut().enabled_switch = Some(enabled_switch));

    let launch_switch = add_toggle_button(parent, 24.0, 244.0, sel!(toggleLaunchAtLogin:), delegate);
    add_label(
        parent,
        "登录 macOS 后自动启动",
        148.0,
        250.0,
        260.0,
        20.0,
        13.0,
        false,
        None,
    );
    UI.with(|state| state.borrow_mut().launch_switch = Some(launch_switch));

    let debug_switch = add_toggle_button(parent, 24.0, 208.0, sel!(toggleDebug:), delegate);
    add_label(
        parent,
        "记录原始 HID 报文（排查时开启）",
        148.0,
        214.0,
        330.0,
        20.0,
        13.0,
        false,
        None,
    );
    UI.with(|state| state.borrow_mut().debug_switch = Some(debug_switch));

    let menu_mode_switch = add_toggle_button(
        parent,
        24.0,
        172.0,
        sel!(toggleMenuBarIcon:),
        delegate,
    );
    add_label(
        parent,
        "常驻位置：程序坞（低内存）/ 菜单栏（系统界面更占内存）",
        148.0,
        178.0,
        430.0,
        20.0,
        13.0,
        false,
        None,
    );
    UI.with(|state| state.borrow_mut().menu_mode_switch = Some(menu_mode_switch));

    add_separator(parent, 24.0, 150.0, 672.0);
    add_label(
        parent,
        "按键方案备份",
        24.0,
        124.0,
        200.0,
        20.0,
        14.0,
        true,
        None,
    );

    add_button(
        parent,
        "导入方案",
        24.0,
        88.0,
        112.0,
        32.0,
        sel!(importScheme:),
        delegate,
    );
    add_button(
        parent,
        "导出方案",
        144.0,
        88.0,
        112.0,
        32.0,
        sel!(exportScheme:),
        delegate,
    );
    add_button(
        parent,
        "恢复默认",
        264.0,
        88.0,
        104.0,
        32.0,
        sel!(resetDefaults:),
        delegate,
    );

    add_button(
        parent,
        "输入监控",
        400.0,
        88.0,
        96.0,
        32.0,
        sel!(openInputSettings:),
        delegate,
    );
    add_button(
        parent,
        "辅助功能",
        504.0,
        88.0,
        116.0,
        32.0,
        sel!(openAccessibilitySettings:),
        delegate,
    );

    add_label(
        parent,
        "方案文件为 JSON，可在另一台 Mac 上导入；配置修改会自动保存。电源键长按和方向键原生长按保持不变。",
        24.0,
        54.0,
        672.0,
        18.0,
        11.0,
        false,
        Some(&NSColor::secondaryLabelColor()),
    );
    add_label(
        parent,
        "Yiser-J6 Bridge 1.2.1 · 本地运行，无网络请求",
        24.0,
        30.0,
        672.0,
        16.0,
        10.0,
        false,
        Some(&NSColor::tertiaryLabelColor()),
    );
}

fn add_label(
    parent: &NSView,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    font_size: f64,
    bold: bool,
    color: Option<&NSColor>,
) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let label = NSTextField::labelWithString(&ns_str(text), mtm);
    label.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
    let font = if bold {
        NSFont::boldSystemFontOfSize(font_size)
    } else {
        NSFont::systemFontOfSize(font_size)
    };
    label.setFont(Some(&font));
    if let Some(color) = color {
        label.setTextColor(Some(color));
    }
    label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    parent.addSubview(&label);
    label
}

fn add_button(
    parent: &NSView,
    title: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    action: objc2::runtime::Sel,
    target: &AppDelegate,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &ns_str(title),
            Some(target as &AnyObject),
            Some(action),
            mtm,
        )
    };
    button.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
    button.setButtonType(NSButtonType::MomentaryPushIn);
    parent.addSubview(&button);
    button
}

fn add_toggle_button(
    parent: &NSView,
    x: f64,
    y: f64,
    action: objc2::runtime::Sel,
    target: &AppDelegate,
) -> Retained<NSButton> {
    add_button(parent, "状态", x, y, 112.0, 28.0, action, target)
}

fn add_separator(parent: &NSView, x: f64, y: f64, width: f64) {
    let mtm = MainThreadMarker::new().unwrap();
    let separator: Retained<NSBox> = unsafe {
        msg_send![
            NSBox::alloc(mtm),
            initWithFrame: NSRect::new(NSPoint::new(x, y), NSSize::new(width, 1.0))
        ]
    };
    separator.setBoxType(NSBoxType::Separator);
    parent.addSubview(&separator);
}

fn open_settings_process() {
    if let Ok(executable) = std::env::current_exe() {
        let _ = Command::new(executable)
            .arg("--settings-window")
            .spawn();
    }
}

fn show_settings_window() {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.activate();

    let delegate = DELEGATE
        .with(|slot| slot.borrow().clone())
        .expect("AppDelegate 尚未初始化");
    ensure_settings_window(mtm, &delegate);

    UI.with(|state| {
        if let Some(window) = state.borrow().window.clone() {
            window.makeKeyAndOrderFront(None);
            window.orderFrontRegardless();
        }
    });
    refresh_controls();
}

fn release_settings_window() {
    UI.with(|ui| {
        let mut state = ui.borrow_mut();
        state.window = None;
        state.status_label = None;
        state.shortcut_buttons = [const { None }; 14];
        state.enabled_switch = None;
        state.launch_switch = None;
        state.debug_switch = None;
        state.menu_mode_switch = None;
    });

    // AppKit 关闭窗口后，malloc 仍可能保留大块已释放页面；延迟到事件循环排空后归还。
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    });
}

fn quit_app() {
    SHUTDOWN.store(true, std::sync::atomic::Ordering::SeqCst);
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm).terminate(None);
}

fn with_config<F>(f: F)
where
    F: FnOnce(&mut Config),
{
    if let Some(config) = CONFIG.get() {
        let mut guard = config.lock().unwrap();
        f(&mut guard);
    }
}

fn persist_and_refresh() {
    if let Some(config) = CONFIG.get() {
        let config = config.lock().unwrap().clone();
        if let Err(error) = save_config(&config) {
            logger().log(&format!("保存配置失败：{error}"));
        }
    }
    refresh_controls();
}

fn set_action_by_tag(config: &mut Config, tag: usize, action: Action) {
    let button = tag / 2;
    let is_double = tag % 2 == 1;
    match (button, is_double) {
        (0, false) => config.up = action,
        (0, true) => config.up_double = action,
        (1, false) => config.down = action,
        (1, true) => config.down_double = action,
        (2, false) => config.left = action,
        (2, true) => config.left_double = action,
        (3, false) => config.right = action,
        (3, true) => config.right_double = action,
        (4, false) => config.center = action,
        (4, true) => config.center_double = action,
        (5, false) => config.power = action,
        (5, true) => config.power_double = action,
        (6, false) => config.key2 = action,
        (6, true) => config.key2_double = action,
        _ => {}
    }
}

fn action_by_tag<'a>(config: &'a Config, tag: usize) -> &'a Action {
    let button = tag / 2;
    let is_double = tag % 2 == 1;
    match (button, is_double) {
        (0, false) => &config.up,
        (0, true) => &config.up_double,
        (1, false) => &config.down,
        (1, true) => &config.down_double,
        (2, false) => &config.left,
        (2, true) => &config.left_double,
        (3, false) => &config.right,
        (3, true) => &config.right_double,
        (4, false) => &config.center,
        (4, true) => &config.center_double,
        (5, false) => &config.power,
        (5, true) => &config.power_double,
        (6, false) => &config.key2,
        (6, true) => &config.key2_double,
        _ => &config.up,
    }
}

fn display_action(action: &Action) -> String {
    if !action.enabled || action.key.trim().is_empty() {
        return "已禁用".to_string();
    }
    action
        .key
        .replace("cmd", "⌘")
        .replace("shift", "⇧")
        .replace("option", "⌥")
        .replace("alt", "⌥")
        .replace("ctrl", "⌃")
}

fn refresh_controls() {
    let Some(config_arc) = CONFIG.get() else {
        return;
    };
    let config = config_arc.lock().unwrap();
    let launch_enabled = launch_agent_enabled();

    UI.with(|ui| {
        let state = ui.borrow();
        for (tag, button) in state.shortcut_buttons.iter().enumerate() {
            if let Some(button) = button {
                button.setTitle(&ns_str(&display_action(action_by_tag(&config, tag))));
            }
        }
        if let Some(button) = &state.enabled_switch {
            button.setTitle(&ns_str(if config.enabled {
                "● 已启用"
            } else {
                "○ 已暂停"
            }));
        }
        if let Some(button) = &state.debug_switch {
            button.setTitle(&ns_str(if config.debug {
                "● 调试开"
            } else {
                "○ 调试关"
            }));
        }
        if let Some(button) = &state.menu_mode_switch {
            button.setTitle(&ns_str(if config.menu_bar_icon {
                "● 菜单栏"
            } else {
                "● 程序坞"
            }));
        }
        let launch_state = if launch_enabled {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        };
        if let Some(button) = &state.launch_switch {
            button.setTitle(&ns_str(if launch_enabled {
                "● 开机启动"
            } else {
                "○ 未启动"
            }));
        }
        if let Some(item) = &state.launch_menu_item {
            item.setState(launch_state);
        }
    });
}

fn update_status() {
    let trusted = unsafe { crate::AXIsProcessTrusted() };
    let hid_open = HID_OPENED.load(std::sync::atomic::Ordering::Relaxed);
    let enabled = CONFIG
        .get()
        .map(|config| config.lock().unwrap().enabled)
        .unwrap_or(true);

    let text = if SETTINGS_ONLY.load(Ordering::SeqCst) {
        "设置窗口：保存后后台服务自动重载".to_string()
    } else if !enabled {
        "已暂停：指环按键转换已关闭".to_string()
    } else if !trusted {
        "需要“辅助功能”权限才能发送按键".to_string()
    } else if !hid_open {
        "正在等待输入监控权限或 Yiser-J6 连接…".to_string()
    } else {
        "运行中：Yiser-J6 已连接".to_string()
    };

    UI.with(|ui| {
        let state = ui.borrow();
        if let Some(label) = &state.status_label {
            label.setStringValue(&ns_str(&text));
        }
        if let Some(item) = &state.status_menu_item {
            item.setTitle(&ns_str(&format!("状态：{text}")));
        }
    });
}

fn begin_capture(button: &CaptureButton) {
    button.setTitle(ns_string!("请按下新快捷键…"));
    let mtm = MainThreadMarker::new().unwrap();
    if let Some(window) = button.window() {
        window.makeFirstResponder(Some(button));
    }
    let _ = mtm;
}

fn handle_capture_key(index: usize, event: &objc2_app_kit::NSEvent) {
    let key_code = event.keyCode();
    let flags = event.modifierFlags();

    if key_code == 53 {
        refresh_controls();
        return;
    }

    if key_code == 51 {
        with_config(|config| set_action_by_tag(config, index, Action::disabled()));
        persist_and_refresh();
        return;
    }

    let mut parts = Vec::new();
    if flags.contains(objc2_app_kit::NSEventModifierFlags::Command) {
        parts.push("cmd");
    }
    if flags.contains(objc2_app_kit::NSEventModifierFlags::Shift) {
        parts.push("shift");
    }
    if flags.contains(objc2_app_kit::NSEventModifierFlags::Control) {
        parts.push("ctrl");
    }
    if flags.contains(objc2_app_kit::NSEventModifierFlags::Option) {
        parts.push("option");
    }

    let base = key_code_to_name(key_code).map(str::to_string).or_else(|| {
        event
            .charactersIgnoringModifiers()
            .and_then(|value| value.to_string().chars().next())
            .map(|character| character.to_ascii_lowercase().to_string())
    });

    let Some(base) = base else {
        return;
    };
    parts.push(&base);
    let spec = parts.join("+");

    if parse_key_spec(&spec).is_none() {
        show_alert("快捷键不受支持", &format!("无法识别：{spec}"));
        refresh_controls();
        return;
    }

    with_config(|config| set_action_by_tag(config, index, Action::new(&spec)));
    persist_and_refresh();
}

fn reset_defaults() {
    with_config(|config| *config = Config::default(false));
    persist_and_refresh();
    show_alert(
        "已恢复默认按键方案",
        "上下左右、中间空格和 2号键 ⌘+Shift+5 已恢复；双击和电源键单击默认为禁用。",
    );
}

pub(crate) fn export_scheme_to_file(path: &std::path::Path, config: &Config) -> Result<(), String> {
    let scheme = SchemeFile::from_config(config, launch_agent_enabled());
    let json = serde_json::to_string_pretty(&scheme).map_err(|error| error.to_string())?;
    fs::write(path, json).map_err(|error| error.to_string())?;
    logger().log(&format!("按键方案已导出：{}", path.display()));
    Ok(())
}

pub(crate) fn import_scheme_from_file(
    path: &std::path::Path,
    config: &mut Config,
) -> Result<Option<bool>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("无法读取文件：{error}"))?;
    let scheme: SchemeFile =
        serde_json::from_str(&text).map_err(|error| format!("文件不是有效的按键方案：{error}"))?;
    scheme.apply(config)?;
    logger().log(&format!("按键方案已导入：{}", path.display()));
    Ok(scheme.settings.launch_at_login)
}

fn export_scheme(mtm: MainThreadMarker) {
    let Some(config_arc) = CONFIG.get() else {
        return;
    };
    let config = config_arc.lock().unwrap().clone();

    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(ns_string!("YiserJ6-按键方案.json"));
    if panel.runModal() != 1 {
        return;
    }
    let Some(url) = panel.URL() else {
        return;
    };
    let Some(path) = url.path() else {
        return;
    };
    let path_buf = PathBuf::from(path.to_string());

    match export_scheme_to_file(&path_buf, &config) {
        Ok(()) => show_alert(
            "导出成功",
            &format!("方案文件已保存到：\n{}", path_buf.display()),
        ),
        Err(error) => show_alert("导出失败", &error),
    }
}

fn import_scheme(mtm: MainThreadMarker) {
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    if panel.runModal() != 1 {
        return;
    }
    let Some(url) = panel.URL() else {
        return;
    };
    let Some(path) = url.path() else {
        return;
    };
    let path_buf = PathBuf::from(path.to_string());

    let Some(config_arc) = CONFIG.get() else {
        return;
    };
    let mut config = config_arc.lock().unwrap();
    let launch_at_login = match import_scheme_from_file(&path_buf, &mut config) {
        Ok(value) => value,
        Err(error) => {
            show_alert("导入失败", &error);
            return;
        }
    };
    if let Some(launch_at_login) = launch_at_login {
        if let Err(error) = set_launch_at_login(launch_at_login) {
            show_alert("无法更新开机启动", &error);
        }
    }
    let cloned = config.clone();
    drop(config);

    if let Err(error) = save_config(&cloned) {
        show_alert("保存失败", &error.to_string());
        return;
    }
    refresh_controls();
    show_alert("导入成功", "按键方案已应用并自动保存。");
}

fn show_alert(title: &str, message: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns_str(title));
    alert.setInformativeText(&ns_str(message));
    alert.addButtonWithTitle(ns_string!("好"));
    alert.runModal();
}

fn open_system_settings(pane: &str) {
    let url_text = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
    if let Some(url) = NSURL::URLWithString(&ns_str(&url_text)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn launch_agent_path() -> PathBuf {
    home_dir().join("Library/LaunchAgents/com.yiser.j6bridge.plist")
}

fn launch_agent_enabled() -> bool {
    // 开关表示“已配置登录启动”，而不是当前进程是否恰好被 launchd 加载。
    // 关闭时会删除 plist；手动 bootout 只影响本次运行，不改变登录启动配置。
    launch_agent_path().exists()
}

fn launchctl_uid() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| "501".to_string())
}

pub(crate) fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    let uid = launchctl_uid();
    let label = "com.yiser.j6bridge";
    let plist_path = launch_agent_path();
    let service_target = format!("gui/{uid}/{label}");

    if !enabled {
        let _ = Command::new("launchctl")
            .args(["disable", &service_target])
            .status();
        let _ = fs::remove_file(&plist_path);
        return Ok(());
    }

    let service_loaded = Command::new("launchctl")
        .args(["print", &service_target])
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    if !service_loaded {
        let _ = Command::new("launchctl")
            .args(["enable", &service_target])
            .status();
    }

    if let Some(parent) = plist_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let installed_executable =
        PathBuf::from("/Applications/YiserJ6Bridge.app/Contents/MacOS/yiser-j6-bridge");
    let current_executable = std::env::current_exe().ok();
    let executable = if current_executable
        .as_ref()
        .is_some_and(|path| path.starts_with("/Applications/YiserJ6Bridge.app"))
    {
        current_executable.unwrap()
    } else if installed_executable.exists() {
        installed_executable
    } else {
        current_executable.unwrap_or(installed_executable)
    };
    let executable_text = executable
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let home = home_dir().to_string_lossy().to_string();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{label}</string>
    <key>ProgramArguments</key>
    <array><string>{executable_text}</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key>
    <dict><key>SuccessfulExit</key><false/></dict>
    <key>ThrottleInterval</key><integer>10</integer>
    <key>ProcessType</key><string>Background</string>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>StandardOutPath</key><string>{home}/Library/Logs/YiserJ6Bridge.launchd.out.log</string>
    <key>StandardErrorPath</key><string>{home}/Library/Logs/YiserJ6Bridge.launchd.err.log</string>
</dict>
</plist>
"#
    );

    fs::write(&plist_path, plist).map_err(|error| error.to_string())?;

    if !service_loaded {
        let domain = format!("gui/{uid}");
        let _ = Command::new("launchctl")
            .args(["bootstrap", &domain, &plist_path.to_string_lossy()])
            .status();
    }
    Ok(())
}

#[cfg(test)]
mod scheme_tests {
    use super::*;

    #[test]
    fn scheme_round_trip_preserves_mappings_and_settings() {
        let mut config = Config::default(false);
        config.up = Action::new("cmd+shift+a");
        config.center = Action::disabled();
        config.enabled = false;
        config.debug = true;
        config.menu_bar_icon = true;

        let scheme = SchemeFile::from_config(&config, true);
        let json = serde_json::to_string(&scheme).unwrap();
        let parsed: SchemeFile = serde_json::from_str(&json).unwrap();

        let mut restored = Config::default(false);
        parsed.apply(&mut restored).unwrap();

        assert_eq!(restored.up.key, "cmd+shift+a");
        assert!(restored.up.enabled);
        assert!(!restored.center.enabled);
        assert!(!restored.enabled);
        assert!(restored.debug);
        assert!(restored.menu_bar_icon);
    }

    #[test]
    fn scheme_round_trip_preserves_power_and_double_actions() {
        let mut config = Config::default(false);
        config.power = Action::new("cmd+p");
        config.power_double = Action::new("cmd+shift+p");
        config.up_double = Action::new("cmd+up");
        config.key2_double = Action::disabled();

        let scheme = SchemeFile::from_config(&config, false);
        let json = serde_json::to_string(&scheme).unwrap();
        let parsed: SchemeFile = serde_json::from_str(&json).unwrap();

        let mut restored = Config::default(false);
        parsed.apply(&mut restored).unwrap();

        assert_eq!(restored.power.key, "cmd+p");
        assert_eq!(restored.power_double.key, "cmd+shift+p");
        assert_eq!(restored.up_double.key, "cmd+up");
        assert!(!restored.key2_double.enabled);
    }

    #[test]
    fn legacy_scheme_without_double_fields_imports_as_disabled() {
        let legacy = r#"{
            "app": "Yiser-J6 Bridge",
            "version": 1,
            "exported_at": "2026-12-29T00:00:00Z",
            "mappings": {
                "up": "up",
                "down": "down",
                "left": "left",
                "right": "right",
                "center": "space",
                "key2": "cmd+shift+5"
            },
            "settings": {"enabled": true, "debug": false, "launch_at_login": false}
        }"#;
        let parsed: SchemeFile = serde_json::from_str(legacy).unwrap();
        let mut config = Config::default(false);
        parsed.apply(&mut config).unwrap();

        assert_eq!(config.key2.key, "cmd+shift+5");
        assert!(!config.power.enabled);
        assert!(!config.power_double.enabled);
        assert!(!config.up_double.enabled);
        assert!(!config.key2_double.enabled);
    }

    #[test]
    fn scheme_rejects_invalid_shortcut_without_overwriting() {
        let mut config = Config::default(false);
        let original = config.up.key.clone();
        let mut scheme = SchemeFile::from_config(&config, false);
        scheme.mappings.up = "cmd+not-a-real-key".to_string();

        assert!(scheme.apply(&mut config).is_err());
        assert_eq!(config.up.key, original);
    }
}

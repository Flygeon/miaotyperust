#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
mod windows {

    use std::collections::HashSet;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Controls::BST_CHECKED;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS_NAME: &str = "MiaoTyperMainWindow";
    const APP_TITLE: &str = "喵尾巴 MiaoTyper";
    const ID_TRIGGERS: i32 = 101;
    const ID_SUFFIX: i32 = 102;
    const ID_ENABLED: i32 = 103;
    const ID_SAVE: i32 = 104;
    const ID_HIDE: i32 = 105;
    const ID_ABOUT: i32 = 106;
    const ID_EXCLUDED_PROGRAMS: i32 = 107;
    const ID_SUFFIX_ON_ENTER: i32 = 108;
    const TRAY_ID: u32 = 1;
    const WM_TRAY: u32 = WM_APP + 1;
    const MENU_OPEN: usize = 201;
    const MENU_TOGGLE: usize = 202;
    const MENU_EXIT: usize = 203;

    #[derive(Clone)]
    struct Config {
        triggers: String,
        suffix: String,
        enabled: bool,
        excluded_programs: String,
        suffix_on_enter: bool,
    }

    impl Default for Config {
        fn default() -> Self {
            Self {
                triggers: ".!?".to_string(),
                suffix: "喵".to_string(),
                enabled: true,
                excluded_programs: String::new(),
                suffix_on_enter: false,
            }
        }
    }

    struct AppState {
        config: Config,
        trigger_keys: HashSet<(u32, bool)>,
        pressed_keys: HashSet<u32>,
        hook: HHOOK,
        hwnd: HWND,
        exiting: bool,
        active_window: HWND,
        line_has_content: bool,
        last_was_punctuation: bool,
        punctuation_has_suffix: bool,
    }

    unsafe impl Send for AppState {}

    static STATE: OnceLock<Mutex<AppState>> = OnceLock::new();

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn config_path() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("MiaoTyper")
            .join("config.ini")
    }

    fn load_config() -> Config {
        let path = config_path();
        let Ok(content) = fs::read_to_string(path) else {
            return Config::default();
        };
        parse_config(&content)
    }

    fn parse_config(content: &str) -> Config {
        let mut config = Config::default();
        for line in content.lines() {
            if let Some((key, value)) = line.split_once('=') {
                match key.trim() {
                    "triggers" => config.triggers = value.trim().to_string(),
                    "suffix" => config.suffix = value.to_string(),
                    "enabled" => config.enabled = value.trim() != "false",
                    "excluded_programs" => config.excluded_programs = value.trim().to_string(),
                    "suffix_on_enter" => config.suffix_on_enter = value.trim() == "true",
                    _ => {}
                }
            }
        }
        if config.triggers.trim().is_empty() {
            config.triggers = ".!?".to_string();
        }
        config
    }

    fn save_config(config: &Config) -> std::io::Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let suffix = config.suffix.replace(['\r', '\n'], "");
        let triggers = config.triggers.replace(['\r', '\n'], "");
        let excluded_programs = config.excluded_programs.replace(['\r', '\n', '|'], ";");
        fs::write(
            path,
            format!(
                "triggers={triggers}\nsuffix={suffix}\nenabled={}\nexcluded_programs={excluded_programs}\nsuffix_on_enter={}\n",
                config.enabled, config.suffix_on_enter
            ),
        )
    }

    fn trigger_keys(triggers: &str) -> HashSet<(u32, bool)> {
        let mut keys = HashSet::new();
        for ch in triggers.chars() {
            let alias = match ch {
                '.' | '。' => Some((VK_OEM_PERIOD as u32, false)),
                ',' | '，' => Some((VK_OEM_COMMA as u32, false)),
                '?' | '？' => Some((VK_OEM_2 as u32, true)),
                '/' => Some((VK_OEM_2 as u32, false)),
                '!' | '！' => Some((0x31, true)),
                ';' | '；' => Some((VK_OEM_1 as u32, false)),
                ':' | '：' => Some((VK_OEM_1 as u32, true)),
                '\'' | '‘' | '’' => Some((VK_OEM_7 as u32, false)),
                '"' | '“' | '”' => Some((VK_OEM_7 as u32, true)),
                '[' | '【' | '「' | '『' => Some((VK_OEM_4 as u32, false)),
                ']' | '】' | '」' | '』' => Some((VK_OEM_6 as u32, false)),
                '\\' | '、' => Some((VK_OEM_5 as u32, false)),
                '-' | '—' => Some((VK_OEM_MINUS as u32, false)),
                '=' => Some((VK_OEM_PLUS as u32, false)),
                _ => None,
            };
            if let Some(alias) = alias {
                keys.insert(alias);
            } else {
                let mut encoded = [0u16; 2];
                let units = ch.encode_utf16(&mut encoded);
                if units.len() == 1 {
                    let key = unsafe { VkKeyScanW(units[0]) };
                    if key != -1 {
                        keys.insert(((key as u16 & 0xff) as u32, key & 0x100 != 0));
                    }
                }
            }
        }
        keys
    }

    fn excluded_entries(value: &str) -> Vec<String> {
        value
            .split([';', ',', '|'])
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| entry.replace('/', "\\").to_lowercase())
            .collect()
    }

    fn is_excluded_program(path: &str, entries: &[String]) -> bool {
        let normalized = path.replace('/', "\\").to_lowercase();
        let file_name = normalized.rsplit('\\').next().unwrap_or(&normalized);
        entries.iter().any(|entry| {
            if entry.contains('\\') {
                normalized == *entry
            } else {
                file_name == entry
            }
        })
    }

    fn foreground_process_path() -> Option<String> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut process_id = 0;
            GetWindowThreadProcessId(hwnd, &mut process_id);
            if process_id == 0 {
                return None;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
            if process.is_null() {
                return None;
            }
            let mut buffer = vec![0u16; 32768];
            let mut length = buffer.len() as u32;
            let succeeded =
                QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) != 0;
            CloseHandle(process);
            succeeded.then(|| String::from_utf16_lossy(&buffer[..length as usize]))
        }
    }

    fn get_text(hwnd: HWND, id: i32) -> String {
        unsafe {
            let control = GetDlgItem(hwnd, id);
            let length = GetWindowTextLengthW(control);
            let mut buffer = vec![0u16; length as usize + 1];
            GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32);
            String::from_utf16_lossy(&buffer[..length as usize])
        }
    }

    fn set_text(hwnd: HWND, id: i32, value: &str) {
        unsafe {
            SetWindowTextW(GetDlgItem(hwnd, id), wide(value).as_ptr());
        }
    }

    fn message(hwnd: HWND, text: &str, title: &str, flags: MESSAGEBOX_STYLE) {
        unsafe {
            MessageBoxW(hwnd, wide(text).as_ptr(), wide(title).as_ptr(), flags);
        }
    }

    fn save_from_window(hwnd: HWND) {
        let mut triggers = get_text(hwnd, ID_TRIGGERS).trim().to_string();
        if triggers.is_empty() {
            triggers = ".!?".to_string();
            set_text(hwnd, ID_TRIGGERS, &triggers);
        }
        let suffix = get_text(hwnd, ID_SUFFIX);
        let excluded_programs = get_text(hwnd, ID_EXCLUDED_PROGRAMS).trim().to_string();
        let enabled = unsafe {
            SendMessageW(GetDlgItem(hwnd, ID_ENABLED), BM_GETCHECK, 0, 0) == BST_CHECKED as isize
        };
        let suffix_on_enter = unsafe {
            SendMessageW(GetDlgItem(hwnd, ID_SUFFIX_ON_ENTER), BM_GETCHECK, 0, 0)
                == BST_CHECKED as isize
        };
        let config = Config {
            triggers,
            suffix,
            enabled,
            excluded_programs,
            suffix_on_enter,
        };
        match save_config(&config) {
            Ok(()) => {
                if let Some(state) = STATE.get() {
                    let mut state = state.lock().unwrap();
                    state.trigger_keys = trigger_keys(&config.triggers);
                    state.config = config;
                }
                message(
                    hwnd,
                    "设置已保存并立即生效。",
                    APP_TITLE,
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            Err(error) => message(
                hwnd,
                &format!("无法保存设置：{error}"),
                APP_TITLE,
                MB_OK | MB_ICONERROR,
            ),
        }
    }

    fn sync_enabled_control(hwnd: HWND, enabled: bool) {
        unsafe {
            SendMessageW(
                GetDlgItem(hwnd, ID_ENABLED),
                BM_SETCHECK,
                if enabled { BST_CHECKED as usize } else { 0 },
                0,
            );
        }
    }

    fn set_enabled(enabled: bool) {
        if let Some(state) = STATE.get() {
            let (config, hwnd) = {
                let mut state = state.lock().unwrap();
                state.config.enabled = enabled;
                (state.config.clone(), state.hwnd)
            };
            sync_enabled_control(hwnd, enabled);
            let _ = save_config(&config);
        }
    }

    fn add_tray_icon(hwnd: HWND) {
        unsafe {
            let mut data: NOTIFYICONDATAW = zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = TRAY_ID;
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = WM_TRAY;
            data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            let tip = wide("喵尾巴 MiaoTyper");
            let length = tip.len().min(data.szTip.len());
            data.szTip[..length].copy_from_slice(&tip[..length]);
            Shell_NotifyIconW(NIM_ADD, &data);
        }
    }

    fn remove_tray_icon(hwnd: HWND) {
        unsafe {
            let mut data: NOTIFYICONDATAW = zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = TRAY_ID;
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    fn show_tray_menu(hwnd: HWND) {
        unsafe {
            let enabled = STATE
                .get()
                .map(|state| state.lock().unwrap().config.enabled)
                .unwrap_or(false);
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, MENU_OPEN, wide("打开").as_ptr());
            AppendMenuW(
                menu,
                MF_STRING | if enabled { MF_CHECKED } else { 0 },
                MENU_TOGGLE,
                wide("启用输入增强").as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出").as_ptr());
            let mut point: POINT = zeroed();
            GetCursorPos(&mut point);
            SetForegroundWindow(hwnd);
            TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, 0, hwnd, null());
            DestroyMenu(menu);
        }
    }

    fn inject_suffix_and_key(suffix: &str, vk_code: u32) {
        let units: Vec<u16> = suffix.encode_utf16().collect();
        let mut inputs = Vec::with_capacity(units.len() * 2 + 2);
        for unit in units {
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        inputs.push(key_input(vk_code as u16, 0, 0));
        inputs.push(key_input(vk_code as u16, 0, KEYEVENTF_KEYUP));
        if !inputs.is_empty() {
            unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    size_of::<INPUT>() as i32,
                );
            }
        }
    }

    fn inject_suffix_before_enter(suffix: &str, before_punctuation: bool) {
        let units: Vec<u16> = suffix.encode_utf16().collect();
        let extra = if before_punctuation { 6 } else { 2 };
        let mut inputs = Vec::with_capacity(units.len() * 2 + extra);
        if before_punctuation {
            push_key(&mut inputs, VK_LEFT);
        }
        for unit in units {
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        if before_punctuation {
            push_key(&mut inputs, VK_RIGHT);
        }
        push_key(&mut inputs, VK_RETURN);
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            );
        }
    }

    fn push_key(inputs: &mut Vec<INPUT>, vk: u16) {
        inputs.push(key_input(vk, 0, 0));
        inputs.push(key_input(vk, 0, KEYEVENTF_KEYUP));
    }

    fn is_punctuation_key(vk_code: u32, shift: bool) -> bool {
        matches!(
            vk_code as u16,
            VK_OEM_PERIOD
                | VK_OEM_COMMA
                | VK_OEM_1
                | VK_OEM_2
                | VK_OEM_4
                | VK_OEM_5
                | VK_OEM_6
                | VK_OEM_7
                | VK_OEM_MINUS
        ) || (vk_code == 0x31 && shift)
    }

    fn is_content_key(vk_code: u32) -> bool {
        (0x30..=0x5a).contains(&vk_code)
            || (VK_NUMPAD0 as u32..=VK_DIVIDE as u32).contains(&vk_code)
            || vk_code == VK_SPACE as u32
    }

    fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code < 0 {
            return unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) };
        }
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if event.flags & LLKHF_INJECTED != 0 {
            return unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) };
        }
        let is_down = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
        let is_up = wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize;
        if let Some(state) = STATE.get() {
            if is_up {
                state.lock().unwrap().pressed_keys.remove(&event.vkCode);
            } else if is_down {
                let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL as i32) } < 0;
                let alt = unsafe { GetAsyncKeyState(VK_MENU as i32) } < 0;
                let shift = unsafe { GetAsyncKeyState(VK_SHIFT as i32) } < 0;
                let win = unsafe { GetAsyncKeyState(VK_LWIN as i32) } < 0
                    || unsafe { GetAsyncKeyState(VK_RWIN as i32) } < 0;
                let foreground = unsafe { GetForegroundWindow() };
                let candidate = {
                    let mut state = state.lock().unwrap();
                    if state.active_window != foreground {
                        state.active_window = foreground;
                        state.line_has_content = false;
                        state.last_was_punctuation = false;
                        state.punctuation_has_suffix = false;
                    }
                    let first_press = state.pressed_keys.insert(event.vkCode);
                    let plain_key = !ctrl && !alt && !win;
                    let is_trigger = state.trigger_keys.contains(&(event.vkCode, shift));
                    let is_enter = event.vkCode == VK_RETURN as u32 && plain_key && !shift;
                    let should_inject = first_press
                        && state.config.enabled
                        && plain_key
                        && (is_trigger || (is_enter && state.config.suffix_on_enter));
                    should_inject.then(|| {
                        (
                            state.config.suffix.clone(),
                            state.config.excluded_programs.clone(),
                            is_trigger,
                            is_enter,
                        )
                    })
                };
                let excluded = candidate.as_ref().is_some_and(|(_, programs, _, _)| {
                    let entries = excluded_entries(programs);
                    !entries.is_empty()
                        && foreground_process_path()
                            .is_some_and(|path| is_excluded_program(&path, &entries))
                });
                if let Some((suffix, _, is_trigger, is_enter)) = candidate
                    && !excluded
                {
                    let mut state = state.lock().unwrap();
                    if is_trigger {
                        state.line_has_content = true;
                        state.last_was_punctuation = true;
                        state.punctuation_has_suffix = true;
                        drop(state);
                        inject_suffix_and_key(&suffix, event.vkCode);
                        return 1;
                    }
                    if is_enter && state.line_has_content {
                        let before_punctuation = state.last_was_punctuation;
                        let already_suffixed = state.punctuation_has_suffix;
                        state.line_has_content = false;
                        state.last_was_punctuation = false;
                        state.punctuation_has_suffix = false;
                        drop(state);
                        if !already_suffixed {
                            inject_suffix_before_enter(&suffix, before_punctuation);
                            return 1;
                        }
                    }
                }
                if !excluded && !ctrl && !alt && !win {
                    let mut state = state.lock().unwrap();
                    if event.vkCode == VK_RETURN as u32 {
                        state.line_has_content = false;
                        state.last_was_punctuation = false;
                        state.punctuation_has_suffix = false;
                    } else if is_punctuation_key(event.vkCode, shift) {
                        state.line_has_content = true;
                        state.last_was_punctuation = true;
                        state.punctuation_has_suffix = false;
                    } else if is_content_key(event.vkCode) || event.vkCode == VK_BACK as u32 {
                        state.line_has_content = true;
                        state.last_was_punctuation = false;
                        state.punctuation_has_suffix = false;
                    }
                }
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CREATE => {
                create_controls(hwnd);
                add_tray_icon(hwnd);
                0
            }
            WM_COMMAND => {
                let id = (wparam & 0xffff) as i32;
                match id {
                    ID_SAVE => save_from_window(hwnd),
                    ID_HIDE => unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                    },
                    ID_ABOUT => message(
                        hwnd,
                        "喵尾巴 MiaoTyperust v3.1\n\n原制作者：LPHLM\nRust重构：Flygeon\nGitHub：https://github.com/Flygeon\n\n本程序仅在本地处理按键，不记录输入内容。",
                        "关于",
                        MB_OK | MB_ICONINFORMATION,
                    ),
                    value if value == MENU_OPEN as i32 => {
                        unsafe { ShowWindow(hwnd, SW_SHOW) };
                        unsafe { SetForegroundWindow(hwnd) };
                    }
                    value if value == MENU_TOGGLE as i32 => {
                        let enabled = STATE
                            .get()
                            .map(|state| !state.lock().unwrap().config.enabled)
                            .unwrap_or(true);
                        set_enabled(enabled);
                    }
                    value if value == MENU_EXIT as i32 => {
                        if let Some(state) = STATE.get() {
                            state.lock().unwrap().exiting = true;
                        }
                        unsafe { DestroyWindow(hwnd) };
                    }
                    _ => {}
                }
                0
            }
            WM_TRAY => {
                match lparam as u32 {
                    WM_LBUTTONDBLCLK => {
                        unsafe { ShowWindow(hwnd, SW_SHOW) };
                        unsafe { SetForegroundWindow(hwnd) };
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                let exiting = STATE
                    .get()
                    .map(|state| state.lock().unwrap().exiting)
                    .unwrap_or(false);
                if exiting {
                    unsafe { DestroyWindow(hwnd) };
                } else {
                    unsafe { ShowWindow(hwnd, SW_HIDE) };
                }
                0
            }
            WM_DESTROY => {
                remove_tray_icon(hwnd);
                if let Some(state) = STATE.get() {
                    let hook = state.lock().unwrap().hook;
                    if !hook.is_null() {
                        unsafe { UnhookWindowsHookEx(hook) };
                    }
                }
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn create_controls(hwnd: HWND) {
        let config = STATE.get().unwrap().lock().unwrap().config.clone();
        unsafe {
            let font = GetStockObject(DEFAULT_GUI_FONT);
            create_control(hwnd, "STATIC", "触发字符", (22, 24, 86, 24), 0, 0, font);
            create_control(
                hwnd,
                "EDIT",
                &config.triggers,
                (112, 20, 260, 26),
                WS_BORDER | ES_AUTOHSCROLL as u32,
                ID_TRIGGERS,
                font,
            );
            create_control(hwnd, "STATIC", "插入后缀", (22, 66, 86, 24), 0, 0, font);
            create_control(
                hwnd,
                "EDIT",
                &config.suffix,
                (112, 62, 260, 26),
                WS_BORDER | ES_AUTOHSCROLL as u32,
                ID_SUFFIX,
                font,
            );
            let checkbox = create_control(
                hwnd,
                "BUTTON",
                "启用输入增强",
                (112, 104, 150, 26),
                BS_AUTOCHECKBOX as u32,
                ID_ENABLED,
                font,
            );
            SendMessageW(
                checkbox,
                BM_SETCHECK,
                if config.enabled {
                    BST_CHECKED as usize
                } else {
                    0
                },
                0,
            );
            create_control(hwnd, "STATIC", "排除程序", (22, 144, 86, 24), 0, 0, font);
            create_control(
                hwnd,
                "EDIT",
                &config.excluded_programs,
                (112, 140, 260, 26),
                WS_BORDER | ES_AUTOHSCROLL as u32,
                ID_EXCLUDED_PROGRAMS,
                font,
            );
            let enter_checkbox = create_control(
                hwnd,
                "BUTTON",
                "回车时自动在句末补后缀",
                (112, 180, 220, 26),
                BS_AUTOCHECKBOX as u32,
                ID_SUFFIX_ON_ENTER,
                font,
            );
            SendMessageW(
                enter_checkbox,
                BM_SETCHECK,
                if config.suffix_on_enter {
                    BST_CHECKED as usize
                } else {
                    0
                },
                0,
            );
            create_control(
                hwnd,
                "BUTTON",
                "保存",
                (112, 224, 80, 30),
                BS_DEFPUSHBUTTON as u32,
                ID_SAVE,
                font,
            );
            create_control(hwnd, "BUTTON", "隐藏", (202, 224, 80, 30), 0, ID_HIDE, font);
            create_control(
                hwnd,
                "BUTTON",
                "关于",
                (292, 224, 80, 30),
                0,
                ID_ABOUT,
                font,
            );
        }
    }

    unsafe fn create_control(
        parent: HWND,
        class: &str,
        text: &str,
        bounds: (i32, i32, i32, i32),
        style: u32,
        id: i32,
        font: HGDIOBJ,
    ) -> HWND {
        let (x, y, width, height) = bounds;
        let control = unsafe {
            CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                parent,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        };
        unsafe { SendMessageW(control, WM_SETFONT, font as usize, 1) };
        control
    }

    pub fn run() {
        unsafe {
            let mutex_name = wide("Local\\MiaoTyper.SingleInstance");
            let _mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let existing = FindWindowW(wide(CLASS_NAME).as_ptr(), null());
                if !existing.is_null() {
                    ShowWindow(existing, SW_SHOW);
                    SetForegroundWindow(existing);
                }
                return;
            }

            let instance = GetModuleHandleW(null());
            let class_name = wide(CLASS_NAME);
            let window_class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
                lpszClassName: class_name.as_ptr(),
                ..zeroed()
            };
            if RegisterClassW(&window_class) == 0 {
                return;
            }

            let config = load_config();
            STATE
                .set(Mutex::new(AppState {
                    trigger_keys: trigger_keys(&config.triggers),
                    config,
                    pressed_keys: HashSet::new(),
                    hook: null_mut(),
                    hwnd: null_mut(),
                    exiting: false,
                    active_window: null_mut(),
                    line_has_content: false,
                    last_was_punctuation: false,
                    punctuation_has_suffix: false,
                }))
                .ok();

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide(APP_TITLE).as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                414,
                306,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), instance, 0);
            {
                let mut state = STATE.get().unwrap().lock().unwrap();
                state.hwnd = hwnd;
                state.hook = hook;
            }
            if hook.is_null() {
                message(
                    hwnd,
                    "无法启动全局键盘监听。",
                    APP_TITLE,
                    MB_OK | MB_ICONERROR,
                );
            }
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn empty_triggers_restore_defaults() {
            let config = parse_config("triggers=\nsuffix=呀\nenabled=false\n");
            assert_eq!(config.triggers, ".!?");
            assert_eq!(config.suffix, "呀");
            assert!(!config.enabled);
            assert!(config.excluded_programs.is_empty());
            assert!(!config.suffix_on_enter);
        }

        #[test]
        fn chinese_and_english_punctuation_share_keys() {
            assert_eq!(trigger_keys("."), trigger_keys("。"));
            assert_eq!(trigger_keys(","), trigger_keys("，"));
            assert_eq!(trigger_keys("?"), trigger_keys("？"));
        }

        #[test]
        fn default_triggers_cover_three_physical_keys() {
            let keys = trigger_keys(".!?");
            assert!(keys.contains(&(VK_OEM_PERIOD as u32, false)));
            assert!(keys.contains(&(0x31, true)));
            assert!(keys.contains(&(VK_OEM_2 as u32, true)));
            assert!(!keys.contains(&(0x31, false)));
            assert!(!keys.contains(&(VK_OEM_2 as u32, false)));
        }

        #[test]
        fn parses_new_config_fields() {
            let config = parse_config(
                "excluded_programs=Code.exe; C:\\Tools\\Editor.exe\nsuffix_on_enter=true\n",
            );
            assert_eq!(config.excluded_programs, "Code.exe; C:\\Tools\\Editor.exe");
            assert!(config.suffix_on_enter);
        }

        #[test]
        fn exclusion_matches_names_and_full_paths_case_insensitively() {
            let entries = excluded_entries(" Code.exe; C:\\Tools\\Editor.exe,notepad.exe ");
            assert!(is_excluded_program(
                "C:\\Users\\Admin\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.EXE",
                &entries
            ));
            assert!(is_excluded_program("c:/tools/editor.exe", &entries));
            assert!(is_excluded_program("C:\\Windows\\NOTEPAD.EXE", &entries));
            assert!(!is_excluded_program("C:\\Tools\\Other.exe", &entries));
        }

        #[test]
        fn punctuation_detection_respects_shift() {
            assert!(is_punctuation_key(VK_OEM_PERIOD as u32, false));
            assert!(is_punctuation_key(0x31, true));
            assert!(!is_punctuation_key(0x31, false));
            assert!(!is_punctuation_key(0x41, false));
        }
    }
}

#[cfg(target_os = "windows")]
fn main() {
    windows::run();
}

#[cfg(target_os = "linux")]
fn main() {
    linux::run();
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
compile_error!("MiaoTyper currently supports Windows and Linux only");

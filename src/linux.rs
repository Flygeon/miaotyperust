use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, Device, EventType, InputEvent, KeyCode};
use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry, Label, Orientation,
};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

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

fn config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(std::env::temp_dir)
        .join("miaotyper")
        .join("config.ini")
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

fn load_config() -> Config {
    fs::read_to_string(config_path())
        .map(|content| parse_config(&content))
        .unwrap_or_default()
}

fn save_config(config: &Config) -> io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        format!(
            "triggers={}\nsuffix={}\nenabled={}\nexcluded_programs={}\nsuffix_on_enter={}\n",
            config.triggers.replace(['\r', '\n'], ""),
            config.suffix.replace(['\r', '\n'], ""),
            config.enabled,
            config.excluded_programs.replace(['\r', '\n'], ""),
            config.suffix_on_enter
        ),
    )
}

pub fn run() {
    let application = Application::builder()
        .application_id("io.github.lplhm.MiaoTyper")
        .build();
    let config = Arc::new(Mutex::new(load_config()));
    let engine_config = Arc::clone(&config);
    thread::spawn(move || {
        if let Err(error) = input_loop(engine_config) {
            eprintln!("MiaoTyper input backend: {error}");
        }
    });
    application.connect_activate(move |application| build_ui(application, Arc::clone(&config)));
    application.run();
}

fn build_ui(application: &Application, config: Arc<Mutex<Config>>) {
    let current = config.lock().unwrap().clone();
    let layout = GtkBox::new(Orientation::Vertical, 10);
    layout.set_margin_top(18);
    layout.set_margin_bottom(18);
    layout.set_margin_start(18);
    layout.set_margin_end(18);

    let triggers = labeled_entry(&layout, "触发字符", &current.triggers);
    let suffix = labeled_entry(&layout, "插入后缀", &current.suffix);
    let excluded = labeled_entry(
        &layout,
        "排除程序（Wayland 不支持）",
        &current.excluded_programs,
    );
    excluded.set_sensitive(false);
    let enabled = CheckButton::with_label("启用输入增强");
    enabled.set_active(current.enabled);
    layout.append(&enabled);
    let suffix_on_enter = CheckButton::with_label("回车时自动在句末补后缀");
    suffix_on_enter.set_active(current.suffix_on_enter);
    layout.append(&suffix_on_enter);
    let status = Label::new(Some("输入后端需要 input 组权限；修改组后请重新登录。"));
    status.set_wrap(true);
    status.set_xalign(0.0);
    layout.append(&status);
    let save = Button::with_label("保存");
    layout.append(&save);

    let save_config_state = Arc::clone(&config);
    save.connect_clicked(move |_| {
        let next = Config {
            triggers: if triggers.text().trim().is_empty() {
                ".!?".to_string()
            } else {
                triggers.text().trim().to_string()
            },
            suffix: suffix.text().to_string(),
            enabled: enabled.is_active(),
            excluded_programs: excluded.text().trim().to_string(),
            suffix_on_enter: suffix_on_enter.is_active(),
        };
        match save_config(&next) {
            Ok(()) => {
                *save_config_state.lock().unwrap() = next;
                status.set_text("设置已保存并立即生效。");
            }
            Err(error) => status.set_text(&format!("保存失败：{error}")),
        }
    });

    let window = ApplicationWindow::builder()
        .application(application)
        .title("喵尾巴 MiaoTyper")
        .default_width(420)
        .default_height(360)
        .resizable(false)
        .child(&layout)
        .build();
    window.present();
}

fn labeled_entry(layout: &GtkBox, title: &str, value: &str) -> Entry {
    let label = Label::new(Some(title));
    label.set_xalign(0.0);
    layout.append(&label);
    let entry = Entry::new();
    entry.set_text(value);
    layout.append(&entry);
    entry
}

fn input_loop(config: Arc<Mutex<Config>>) -> io::Result<()> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for code in 1..=0x2ff {
        keys.insert(KeyCode::new(code));
    }
    let mut output = VirtualDevice::builder()?
        .name("MiaoTyper Virtual Keyboard")
        .with_keys(&keys)?
        .build()?;
    let mut input = evdev::enumerate()
        .map(|(_, device)| device)
        .find(is_keyboard)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "未找到可访问的键盘设备"))?;
    input.grab()?;
    let mut left_shift = false;
    let mut right_shift = false;
    let mut ctrl = false;
    let mut alt = false;
    let mut meta = false;
    let mut line_has_content = false;
    let mut last_punctuation = false;
    let mut punctuation_has_suffix = false;
    loop {
        for event in input.fetch_events()? {
            if event.event_type() != EventType::KEY {
                continue;
            }
            let key = KeyCode::new(event.code());
            let down = event.value() != 0;
            update_modifier(
                key,
                down,
                &mut left_shift,
                &mut right_shift,
                &mut ctrl,
                &mut alt,
                &mut meta,
            );
            let shift = left_shift || right_shift;
            let plain = !ctrl && !alt && !meta;
            let current = config.lock().unwrap().clone();
            let trigger =
                event.value() == 1 && plain && matches_trigger(key, shift, &current.triggers);
            let enter = event.value() == 1 && plain && !shift && key == KeyCode::KEY_ENTER;
            if current.enabled && trigger {
                emit_suffix(&mut output, &current.suffix, left_shift, right_shift)?;
                output.emit(&[event])?;
                line_has_content = true;
                last_punctuation = true;
                punctuation_has_suffix = true;
                continue;
            }
            if current.enabled && current.suffix_on_enter && enter && line_has_content {
                if !punctuation_has_suffix {
                    if last_punctuation {
                        emit_click(&mut output, KeyCode::KEY_LEFT)?;
                    }
                    emit_suffix(&mut output, &current.suffix, false, false)?;
                    if last_punctuation {
                        emit_click(&mut output, KeyCode::KEY_RIGHT)?;
                    }
                }
                output.emit(&[event])?;
                line_has_content = false;
                last_punctuation = false;
                punctuation_has_suffix = false;
                continue;
            }
            output.emit(&[event])?;
            if event.value() == 1 && plain {
                if key == KeyCode::KEY_ENTER {
                    line_has_content = false;
                    last_punctuation = false;
                    punctuation_has_suffix = false;
                } else if is_punctuation(key, shift) {
                    line_has_content = true;
                    last_punctuation = true;
                    punctuation_has_suffix = false;
                } else if is_content(key) || key == KeyCode::KEY_BACKSPACE {
                    line_has_content = true;
                    last_punctuation = false;
                    punctuation_has_suffix = false;
                }
            }
        }
    }
}

fn is_keyboard(device: &Device) -> bool {
    device.name() != Some("MiaoTyper Virtual Keyboard")
        && device.supported_keys().is_some_and(|keys| {
            keys.contains(KeyCode::KEY_A)
                && keys.contains(KeyCode::KEY_Z)
                && keys.contains(KeyCode::KEY_ENTER)
        })
}

fn update_modifier(
    key: KeyCode,
    down: bool,
    left_shift: &mut bool,
    right_shift: &mut bool,
    ctrl: &mut bool,
    alt: &mut bool,
    meta: &mut bool,
) {
    match key {
        KeyCode::KEY_LEFTSHIFT => *left_shift = down,
        KeyCode::KEY_RIGHTSHIFT => *right_shift = down,
        KeyCode::KEY_LEFTCTRL | KeyCode::KEY_RIGHTCTRL => *ctrl = down,
        KeyCode::KEY_LEFTALT | KeyCode::KEY_RIGHTALT => *alt = down,
        KeyCode::KEY_LEFTMETA | KeyCode::KEY_RIGHTMETA => *meta = down,
        _ => {}
    }
}

fn matches_trigger(key: KeyCode, shift: bool, triggers: &str) -> bool {
    triggers.chars().any(|character| match character {
        '.' | '。' => key == KeyCode::KEY_DOT && !shift,
        ',' | '，' => key == KeyCode::KEY_COMMA && !shift,
        '?' | '？' => key == KeyCode::KEY_SLASH && shift,
        '/' => key == KeyCode::KEY_SLASH && !shift,
        '!' | '！' => key == KeyCode::KEY_1 && shift,
        ';' | '；' => key == KeyCode::KEY_SEMICOLON && !shift,
        ':' | '：' => key == KeyCode::KEY_SEMICOLON && shift,
        _ => false,
    })
}

fn is_punctuation(key: KeyCode, shift: bool) -> bool {
    matches!(
        key,
        KeyCode::KEY_DOT | KeyCode::KEY_COMMA | KeyCode::KEY_SLASH | KeyCode::KEY_SEMICOLON
    ) || (key == KeyCode::KEY_1 && shift)
}

fn is_content(key: KeyCode) -> bool {
    (KeyCode::KEY_1.code()..=KeyCode::KEY_0.code()).contains(&key.code())
        || (KeyCode::KEY_Q.code()..=KeyCode::KEY_P.code()).contains(&key.code())
        || (KeyCode::KEY_A.code()..=KeyCode::KEY_L.code()).contains(&key.code())
        || (KeyCode::KEY_Z.code()..=KeyCode::KEY_M.code()).contains(&key.code())
        || key == KeyCode::KEY_SPACE
}

fn emit_suffix(
    output: &mut VirtualDevice,
    suffix: &str,
    left_shift: bool,
    right_shift: bool,
) -> io::Result<()> {
    for character in suffix.chars() {
        emit_unicode(output, character, left_shift, right_shift)?;
    }
    Ok(())
}

fn emit_unicode(
    output: &mut VirtualDevice,
    character: char,
    left_shift: bool,
    right_shift: bool,
) -> io::Result<()> {
    if left_shift {
        emit_up(output, KeyCode::KEY_LEFTSHIFT)?;
    }
    if right_shift {
        emit_up(output, KeyCode::KEY_RIGHTSHIFT)?;
    }
    emit_down(output, KeyCode::KEY_LEFTCTRL)?;
    emit_down(output, KeyCode::KEY_LEFTSHIFT)?;
    emit_click(output, KeyCode::KEY_U)?;
    emit_up(output, KeyCode::KEY_LEFTSHIFT)?;
    emit_up(output, KeyCode::KEY_LEFTCTRL)?;
    for digit in format!("{:x}", character as u32).chars() {
        if let Some(key) = hex_key(digit) {
            emit_click(output, key)?;
        }
    }
    emit_click(output, KeyCode::KEY_ENTER)?;
    if left_shift {
        emit_down(output, KeyCode::KEY_LEFTSHIFT)?;
    }
    if right_shift {
        emit_down(output, KeyCode::KEY_RIGHTSHIFT)?;
    }
    Ok(())
}

fn hex_key(character: char) -> Option<KeyCode> {
    Some(match character {
        '0' => KeyCode::KEY_0,
        '1' => KeyCode::KEY_1,
        '2' => KeyCode::KEY_2,
        '3' => KeyCode::KEY_3,
        '4' => KeyCode::KEY_4,
        '5' => KeyCode::KEY_5,
        '6' => KeyCode::KEY_6,
        '7' => KeyCode::KEY_7,
        '8' => KeyCode::KEY_8,
        '9' => KeyCode::KEY_9,
        'a' => KeyCode::KEY_A,
        'b' => KeyCode::KEY_B,
        'c' => KeyCode::KEY_C,
        'd' => KeyCode::KEY_D,
        'e' => KeyCode::KEY_E,
        'f' => KeyCode::KEY_F,
        _ => return None,
    })
}

fn emit_click(output: &mut VirtualDevice, key: KeyCode) -> io::Result<()> {
    output.emit(&[
        InputEvent::new(EventType::KEY.0, key.code(), 1),
        InputEvent::new(EventType::KEY.0, key.code(), 0),
    ])
}

fn emit_down(output: &mut VirtualDevice, key: KeyCode) -> io::Result<()> {
    output.emit(&[InputEvent::new(EventType::KEY.0, key.code(), 1)])
}

fn emit_up(output: &mut VirtualDevice, key: KeyCode) -> io::Result<()> {
    output.emit(&[InputEvent::new(EventType::KEY.0, key.code(), 0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_keeps_linux_defaults() {
        let config = parse_config("triggers=.!?\nsuffix=呀\nenabled=true\n");
        assert_eq!(config.suffix, "呀");
        assert!(!config.suffix_on_enter);
    }

    #[test]
    fn linux_trigger_mapping_respects_shift() {
        assert!(matches_trigger(KeyCode::KEY_DOT, false, "."));
        assert!(matches_trigger(KeyCode::KEY_1, true, "!"));
        assert!(!matches_trigger(KeyCode::KEY_1, false, "!"));
    }
}

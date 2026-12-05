use cpui::{FontKind, IconName, Key, Shortcut, Ui};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;

const FILE: &str = "preferences.json";
const LICENSE: &str = include_str!("../../LICENSE");

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    General,
    Appearance,
    Shortcuts,
    About,
}

impl SettingsPage {
    pub const ALL: [Self; 4] = [
        Self::General,
        Self::Appearance,
        Self::Shortcuts,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "通用",
            Self::Appearance => "外观",
            Self::Shortcuts => "快捷键",
            Self::About => "关于",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Gear,
            Self::Appearance => IconName::Image,
            Self::Shortcuts => IconName::Keyboard,
            Self::About => IconName::Info,
        }
    }

    pub fn matches(self, query: &str) -> bool {
        let words = match self {
            Self::General => "启动 工作区 文件栏 恢复",
            Self::Appearance => "应用图标 减少动画 动效",
            Self::Shortcuts => "键盘 打印 查找 Ctrl 缩放",
            Self::About => "GitHub 开源许可 更新 版本",
        };
        query.is_empty() || self.label().contains(query) || words.to_lowercase().contains(query)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub restore_workspace: bool,
    pub show_library: bool,
    pub reduce_motion: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            restore_workspace: true,
            show_library: false,
            reduce_motion: false,
        }
    }
}

impl Preferences {
    pub fn load(directory: &Path) -> Self {
        std::fs::read(directory.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(temp.as_file_mut(), self)?;
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        temp.persist(directory.join(FILE)).map_err(|e| e.error)?;
        Ok(())
    }
}

pub fn preferences_row(ui: &mut Ui<'_>, label: &str, description: &str, value: &mut bool) -> bool {
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .p(12)
        .gap(12)
        .rounded(8)
        .bg(theme.muted)
        .children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(label);
                ui.text(description).w_fill().text_sm().muted();
            });
            ui.switch(value, "").aria_label(label).changed()
        })
}

pub fn shortcuts(ui: &mut Ui<'_>) {
    let command = Shortcut::command;
    let key = Shortcut::new;
    for (group, entries) in [
        (
            "文件",
            vec![
                ("新建文件", command('n').to_string()),
                ("打开文件", command('o').to_string()),
                ("打开文件夹", command('o').shift().to_string()),
                ("保存", command('s').to_string()),
                ("另存为", command('s').shift().to_string()),
                ("打印", command('p').to_string()),
            ],
        ),
        (
            "工作区",
            vec![
                ("设置", command(',').to_string()),
                ("查找", command('f').to_string()),
                ("切换下一标签", Shortcut::command(Key::Tab).to_string()),
                (
                    "切换上一标签",
                    Shortcut::command(Key::Tab).shift().to_string(),
                ),
                ("关闭标签", command('w').to_string()),
                ("缩放文档", "Ctrl+鼠标滚轮".into()),
                ("恢复 100%", command('0').to_string()),
            ],
        ),
        (
            "单元格",
            vec![
                ("编辑当前单元格", key(Key::F2).to_string()),
                ("提交并移动", "Enter / Tab".into()),
                ("单元格内换行", key(Key::Enter).alt().to_string()),
                ("取消编辑", key(Key::Escape).to_string()),
            ],
        ),
    ] {
        ui.text(group).text_sm().muted();
        let theme = ui.theme();
        ui.column()
            .w_fill()
            .px(12)
            .rounded(8)
            .bg(theme.muted)
            .children(|ui| {
                for (index, (label, keys)) in entries.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.row().w_fill().h(34).gap(8).children(|ui| {
                        ui.text(label).w_fill();
                        ui.text(keys).font(FontKind::Mono).text_sm().muted();
                    });
                }
            });
    }
}

pub fn license(ui: &mut Ui<'_>) {
    let height = ui.window_size().1;
    let h = (height - 166.).clamp(168., 600.);
    let close = ui
        .sheet("license")
        .side(cpui::Side::Bottom)
        .size(height - 32.)
        .title("GNU General Public License v3.0 or later")
        .children(|ui| {
            ui.scroll().w_fill().h(h).children(|ui| {
                ui.text(LICENSE).w_fill().text_sm().selectable();
            });
            ui.row()
                .w_fill()
                .justify_end()
                .children(|ui| ui.button("关闭").ghost().clicked())
        });
    if close == Some(true) {
        ui.close_dialog("license");
    }
}

pub fn open_repository() -> io::Result<()> {
    let url = format!("https://github.com/{}", crate::update::REPOSITORY);
    crate::launch::open_external(std::ffi::OsStr::new(&url))
}

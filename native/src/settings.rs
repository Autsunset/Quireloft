use crate::locale::tr;
use crate::locale::Language;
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
            Self::General => tr("通用"),
            Self::Appearance => tr("外观"),
            Self::Shortcuts => tr("快捷键"),
            Self::About => tr("关于"),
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
            Self::General => tr("启动 工作区 文件栏 恢复"),
            Self::Appearance => tr("应用图标 减少动画 动效"),
            Self::Shortcuts => tr("键盘 打印 查找 Ctrl 缩放"),
            Self::About => tr("GitHub 开源许可 更新 版本"),
        };
        query.is_empty()
            || self.label().to_lowercase().contains(query)
            || words.to_lowercase().contains(query)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub restore_workspace: bool,
    pub show_library: bool,
    pub reduce_motion: bool,
    pub language: Language,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            restore_workspace: true,
            show_library: false,
            reduce_motion: false,
            language: Language::System,
        }
    }
}

pub fn language_row(ui: &mut Ui<'_>, language: &mut Language, writable: bool) -> bool {
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .p(10)
        .gap(8)
        .rounded(8)
        .bg(theme.muted)
        .children(|ui| {
            ui.text(tr("界面语言")).w_fill();
            ui.select(
                language,
                &[
                    (Language::System, tr("跟随系统")),
                    (Language::SimplifiedChinese, "简体中文"),
                    (Language::TraditionalChinese, "繁體中文"),
                    (Language::English, "English"),
                ],
            )
            .w(146)
            .small()
            .disabled(!writable)
            .aria_label(tr("界面语言"))
            .changed()
        })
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
            tr("文件"),
            vec![
                (tr("新建文件"), command('n').to_string()),
                (tr("打开文件"), command('o').to_string()),
                (tr("打开文件夹"), command('o').shift().to_string()),
                (tr("保存"), command('s').to_string()),
                (tr("另存为"), command('s').shift().to_string()),
                (tr("打印"), command('p').to_string()),
            ],
        ),
        (
            tr("工作区"),
            vec![
                (tr("设置"), command(',').to_string()),
                (tr("查找"), command('f').to_string()),
                (tr("切换下一标签"), Shortcut::command(Key::Tab).to_string()),
                (
                    tr("切换上一标签"),
                    Shortcut::command(Key::Tab).shift().to_string(),
                ),
                (tr("关闭标签"), command('w').to_string()),
                (tr("缩放文档"), tr("Ctrl+鼠标滚轮").into()),
                (tr("恢复 100%"), command('0').to_string()),
            ],
        ),
        (
            tr("单元格"),
            vec![
                (tr("编辑当前单元格"), key(Key::F2).to_string()),
                (tr("提交并移动"), "Enter / Tab".into()),
                (tr("单元格内换行"), key(Key::Enter).alt().to_string()),
                (tr("取消编辑"), key(Key::Escape).to_string()),
            ],
        ),
        (
            "EPUB",
            vec![
                (tr("上一章 / 下一章"), "A / D · ← / →".into()),
                (tr("向上 / 向下滚动"), "W / S · ↑ / ↓".into()),
                (tr("向上 / 向下翻页"), "PgUp / PgDn".into()),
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
    let h = (height - 166.).clamp(168., 400.);
    let close = ui
        .dialog("license")
        .title("GNU General Public License v3.0 or later")
        .children(|ui| {
            ui.scroll().w_fill().h(h).children(|ui| {
                ui.text(LICENSE).w_fill().text_sm().selectable();
            });
            ui.row()
                .w_fill()
                .justify_end()
                .children(|ui| ui.button(tr("关闭")).ghost().clicked())
        });
    if close == Some(true) {
        ui.close_dialog("license");
    }
}

pub fn open_repository() -> io::Result<()> {
    let url = format!("https://github.com/{}", crate::update::REPOSITORY);
    crate::launch::open_external(std::ffi::OsStr::new(&url))
}

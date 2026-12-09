use crate::cad_document;
use crate::locale::Language;
use crate::locale::{localized, tr};
use crate::update::{self, Source};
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
            Self::General => tr("启动 工作区 文件栏 恢复 CAD 线程 性能"),
            Self::Appearance => tr("应用图标 减少动画 动效"),
            Self::Shortcuts => tr("键盘 打印 查找 Ctrl 缩放"),
            Self::About => tr("GitHub 开源许可 更新 版本"),
        };
        query.is_empty()
            || self.label().to_lowercase().contains(query)
            || words.to_lowercase().contains(query)
            || (self == Self::About
                && ["自动更新", "更新来源", "自定义镜像"]
                    .iter()
                    .any(|label| tr(label).to_lowercase().contains(query)))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub restore_workspace: bool,
    pub show_library: bool,
    pub reduce_motion: bool,
    pub language: Language,
    pub auto_update: bool,
    pub update_source: Source,
    pub update_mirror: String,
    pub cad_threads: usize,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            restore_workspace: true,
            show_library: false,
            reduce_motion: false,
            language: Language::System,
            auto_update: true,
            update_source: Source::Auto,
            update_mirror: String::new(),
            cad_threads: cad_document::DEFAULT_THREADS,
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

pub fn cad_threads_row(ui: &mut Ui<'_>, threads: &mut usize, writable: bool) -> bool {
    let theme = ui.theme();
    let available = cad_document::available_threads();
    let mut value = (*threads).clamp(1, available);
    let before = value;
    ui.column()
        .w_fill()
        .p(12)
        .gap(8)
        .rounded(8)
        .bg(theme.muted)
        .children(|ui| {
            ui.row().w_fill().gap(8).children(|ui| {
                ui.text(tr("CAD 绘图线程数")).w_fill();
                ui.number_input(&mut value, 1..=available)
                    .small()
                    .w(64)
                    .aria_label(tr("CAD 绘图线程数"))
                    .disabled(!writable || available == 1);
            });
            ui.text(localized!(
                "复杂图纸绘制上限，当前可用 {available} 个逻辑线程",
                "Limit for complex drawings · {available} logical CPU threads available",
                "複雜圖紙繪圖上限，目前可用 {available} 個邏輯執行緒"
            ))
            .w_fill()
            .text_sm()
            .muted();
        });
    if value != before {
        *threads = value;
        return true;
    }
    false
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

#[cfg(test)]
#[test]
fn update_settings_default_to_on_for_existing_profiles_and_remember_changes() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join(FILE), r#"{"show_library":true}"#).unwrap();
    let mut preferences = Preferences::load(directory.path());
    assert!(preferences.show_library);
    assert!(preferences.auto_update);
    assert_eq!(preferences.cad_threads, 4);
    assert!(preferences.update_source == Source::Auto);

    preferences.auto_update = false;
    preferences.update_source = Source::Custom;
    preferences.update_mirror = "https://mirror.example/proxy".into();
    preferences.cad_threads = 7;
    preferences.save(directory.path()).unwrap();
    let saved = Preferences::load(directory.path());
    assert!(!saved.auto_update);
    assert!(saved.update_source == Source::Custom);
    assert_eq!(saved.update_mirror, preferences.update_mirror);
    assert_eq!(saved.cad_threads, 7);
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

pub fn update_source_row(ui: &mut Ui<'_>, preferences: &mut Preferences) -> bool {
    let theme = ui.theme();
    ui.column()
        .w_fill()
        .p(12)
        .gap(8)
        .rounded(8)
        .bg(theme.muted)
        .children(|ui| {
            let mut changed = ui.row().w_fill().gap(8).children(|ui| {
                ui.text(tr("更新来源")).w_fill();
                ui.select(
                    &mut preferences.update_source,
                    &[
                        (Source::Auto, tr("自动（按延迟选择）")),
                        (Source::GitHub, tr("GitHub 官方源")),
                        (Source::GhProxy, "gh-proxy.com"),
                        (Source::GhFast, "ghfast.top"),
                        (Source::Custom, tr("自定义镜像")),
                    ],
                )
                .small()
                .w(172)
                .aria_label(tr("更新来源"))
                .changed()
            });
            ui.text(tr("版本与校验信息始终来自 GitHub，镜像只用于下载。"))
                .text_sm()
                .muted();
            let show_mirror = match preferences.update_source {
                Source::Custom => true,
                Source::Auto => !preferences.update_mirror.is_empty(),
                _ => false,
            };
            if show_mirror {
                let mut draft =
                    ui.local("update-mirror-input", || preferences.update_mirror.clone());
                let saved = ui.row().w_fill().gap(6).children(|ui| {
                    let input = ui
                        .text_input(&mut draft)
                        .small()
                        .w_fill()
                        .placeholder("https://mirror.example")
                        .aria_label(tr("自定义镜像"))
                        .response();
                    let candidate = if draft.trim().is_empty() {
                        Some(String::new())
                    } else {
                        update::mirror_prefix(&draft)
                    };
                    let pending = candidate
                        .as_ref()
                        .is_some_and(|url| *url != preferences.update_mirror);
                    let save = ui
                        .button(tr("保存镜像"))
                        .small()
                        .disabled(!pending)
                        .clicked();
                    candidate.filter(|_| pending && (save || input.submitted()))
                });
                if let Some(value) = saved {
                    draft.clone_from(&value);
                    preferences.update_mirror = value;
                    changed = true;
                }
                if !draft.trim().is_empty() && update::mirror_prefix(&draft).is_none() {
                    ui.text(tr("请输入不含账号、查询参数或片段的 HTTPS 地址。"))
                        .text_sm()
                        .muted();
                } else {
                    ui.text(tr(
                        "镜像地址应为 HTTPS 前缀，应用会追加完整的 GitHub 下载地址。",
                    ))
                    .text_sm()
                    .muted();
                }
                ui.local_mut("update-mirror-input", String::new, |value| *value = draft);
            }
            changed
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
                (tr("替换文本"), command('r').to_string()),
                (tr("下一处"), Shortcut::new(Key::F3).to_string()),
                (tr("上一处"), Shortcut::new(Key::F3).shift().to_string()),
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

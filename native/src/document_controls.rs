use crate::encoding::Encoding;
use crate::locale::{localized, tr};
use crate::text_document::Ending;
use cpui::{Align, IconName, Side, Ui};

pub fn mode_button(ui: &mut Ui<'_>, label: &str, icon: IconName, selected: bool) -> bool {
    let theme = ui.theme();
    let background = if selected {
        theme.selection
    } else {
        theme.surface.alpha(0.0)
    };
    ui.row()
        .rounded(5)
        .bg(background)
        .children(|ui| crate::theme::icon_action(ui, icon, label, true).clicked())
}

pub enum EncodingAction {
    Read(Encoding),
    Save(Encoding),
}

pub fn encoding_menu(
    ui: &mut Ui<'_>,
    source: Encoding,
    target: Encoding,
    can_read: bool,
    can_save: bool,
) -> Option<EncodingAction> {
    let button = crate::theme::with_button_hover(ui, |ui| {
        ui.button(target.label())
            .small()
            .ghost()
            .aria_label(tr("文档编码"))
            .tooltip(localized!(
                "当前读取编码 {} · 点击可重读或设置保存编码",
                "Current encoding {} · Click to reopen or set save encoding",
                "目前讀取編碼 {} · 點擊可重讀或設定保存編碼",
                source.label()
            ))
            .response()
    });
    ui.dropdown_menu(&button)
        .side(Side::Top)
        .align(Align::End)
        .children(|ui| {
            let choices = |ui: &mut Ui<'_>, selected: Encoding| {
                let options = Encoding::OPTIONS;
                let common = &options[..10];
                let other = &options[10..];
                let menu = |ui: &mut Ui<'_>, options: &[Encoding]| {
                    options.iter().copied().find(|encoding| {
                        ui.menu_item(encoding.label())
                            .checked(*encoding == selected)
                            .clicked()
                    })
                };
                let choice = menu(ui, common);
                let extra = ui
                    .submenu(tr("其他编码"))
                    .children(|ui| menu(ui, other))
                    .flatten();
                choice.or(extra)
            };
            let read = ui
                .submenu(tr("以编码重新打开"))
                .disabled(!can_read)
                .children(|ui| choices(ui, source))
                .flatten();
            let save = ui
                .submenu(tr("设置保存编码"))
                .disabled(!can_save)
                .children(|ui| choices(ui, target))
                .flatten();
            read.map(EncodingAction::Read)
                .or_else(|| save.map(EncodingAction::Save))
        })
        .flatten()
}

pub fn ending_menu(
    ui: &mut Ui<'_>,
    current: Ending,
    chosen: Option<Ending>,
    preserve: bool,
    enabled: bool,
) -> Option<Option<Ending>> {
    let button = crate::theme::with_button_hover(ui, |ui| {
        ui.button(chosen.unwrap_or(current).label())
            .small()
            .ghost()
            .tooltip(tr("文档换行符"))
            .aria_label(tr("文档换行符"))
            .disabled(!enabled)
            .response()
    });
    ui.dropdown_menu(&button)
        .side(Side::Top)
        .align(Align::End)
        .children(|ui| {
            let mut choice = None;
            if preserve
                && ui
                    .menu_item(tr("保留原有换行"))
                    .checked(chosen.is_none())
                    .clicked()
            {
                choice = Some(None);
            }
            for ending in [Ending::Lf, Ending::CrLf, Ending::Cr] {
                if ui
                    .menu_item(ending.label())
                    .checked(chosen == Some(ending))
                    .clicked()
                {
                    choice = Some(Some(ending));
                }
            }
            choice
        })
        .flatten()
}

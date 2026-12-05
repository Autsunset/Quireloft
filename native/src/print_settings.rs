use crate::locale::{localized, tr};
use crate::print::{Job, Source};
use cpui::{Bitmap, Side, Ui};
use quireloft_pdf::imposition::{
    Direction, Faces, Mode, Order, Paper, Scale, Settings, Sides, Watermark,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const DIALOG: &str = "print-settings";

enum Choice {
    Cancel,
    Print,
    Export,
}
pub enum Action {
    Print(Job),
    Export(Job, PathBuf),
}

#[derive(Clone, PartialEq)]
struct PreviewRequest {
    first: usize,
    side: Vec<Option<usize>>,
    settings: Settings,
    grayscale: bool,
    bounds: (u32, u32),
}

type PreviewResult = Result<Bitmap, String>;

#[derive(Default)]
struct Preview {
    rendering: Option<(PreviewRequest, Receiver<PreviewResult>)>,
    result: Option<(PreviewRequest, PreviewResult)>,
}

impl Preview {
    fn image(
        &mut self,
        ui: &Ui<'_>,
        source: &Source,
        request: PreviewRequest,
    ) -> Option<&PreviewResult> {
        if let Some((_, worker)) = &self.rendering {
            let result = match worker.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err(tr("打印预览任务已中断。").into())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let (rendered, _) = self.rendering.take().unwrap();
                self.result = Some((rendered, result));
            }
        }
        if self.result.as_ref().is_some_and(|(key, _)| *key == request) {
            return self.result.as_ref().map(|(_, image)| image);
        }
        if self.rendering.is_none() {
            let (tx, rx) = mpsc::channel();
            let wake = ui.waker();
            let source = source.clone();
            self.rendering = Some((request.clone(), rx));
            std::thread::spawn(move || {
                let result = source.preview(
                    request.first,
                    &request.side,
                    &request.settings,
                    request.grayscale,
                    request.bounds,
                );
                if tx.send(result).is_ok() {
                    wake.wake();
                }
            });
        }
        None
    }
}

pub struct PrintSettings {
    source: Source,
    settings: Settings,
    ranges: String,
    style: u8,
    columns: usize,
    rows: usize,
    order: Order,
    faces: Faces,
    right_binding: bool,
    parity: u8,
    reverse: bool,
    scaling: u8,
    percent: f64,
    watermark: bool,
    mark_text: String,
    mark_color: String,
    mark_opacity: u8,
    mark_diagonal: bool,
    grayscale: bool,
    side: usize,
    preview: Preview,
    planned: Option<(Vec<usize>, Mode, Sides)>,
    export: Option<Job>,
}

impl PrintSettings {
    pub fn new(source: Source) -> Self {
        let ranges = if source.last == 1 {
            "1".into()
        } else {
            format!("1-{}", source.last)
        };
        Self {
            settings: source.default_settings.clone(),
            source,
            ranges,
            style: 0,
            columns: 2,
            rows: 2,
            order: Order::Rows,
            faces: Faces::Both,
            right_binding: false,
            parity: 0,
            reverse: false,
            scaling: 0,
            percent: 100.,
            watermark: false,
            mark_text: tr("内部资料").into(),
            mark_color: "#646b74".into(),
            mark_opacity: 28,
            mark_diagonal: true,
            grayscale: false,
            side: 0,
            preview: Preview::default(),
            planned: None,
            export: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, busy: bool) -> Option<Action> {
        if let Some(paths) = ui.file_dialog_result("pdf-print-export") {
            if let (Some(export), [path]) = (self.export.take(), paths) {
                return Some(Action::Export(export, path.clone()));
            }
        }
        let (w, h) = ui.window_size();
        let controls_width = (w * 0.37).clamp(272., 360.);
        let body_height = (h - 194.).max(180.);
        let preview_width = (w - controls_width - 88.).max(80.);
        let description = self.source.sheet.as_ref().map_or_else(
            || self.source.title.clone(),
            |sheet| format!("{} · {sheet}", self.source.title),
        );
        let choice =
            ui.sheet(DIALOG)
                .side(Side::Bottom)
                .size(h - 28.)
                .title(tr("打印设置"))
                .children(|ui| {
                    ui.text(&description).text_sm().muted().w_fill().truncate();
                    let ready =
                        ui.row().w_fill().gap(16).children(|ui| {
                            let valid = ui
                                .scroll()
                                .w(controls_width)
                                .h(body_height)
                                .gap(8)
                                .pr(9)
                                .children(|ui| self.form(ui));
                            ui.column().w_fill().h(body_height).gap(8).children(|ui| {
                                self.paper(ui, valid, preview_width, body_height - 40.)
                            })
                        });
                    let mut choice = None;
                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        if ui.button(tr("取消")).ghost().clicked() {
                            choice = Some(Choice::Cancel);
                        }
                        if ui
                            .button(tr("导出 PDF"))
                            .outline()
                            .disabled(!ready || busy)
                            .clicked()
                        {
                            choice = Some(Choice::Export);
                        }
                        if ui
                            .button(tr("打印"))
                            .primary()
                            .disabled(!ready || busy)
                            .clicked()
                        {
                            choice = Some(Choice::Print);
                        }
                    });
                    choice
                })
                .flatten();
        match choice {
            Some(Choice::Cancel) => ui.close_dialog(DIALOG),
            Some(Choice::Print) => {
                let job = self.job()?;
                ui.close_dialog(DIALOG);
                return Some(Action::Print(job));
            }
            Some(Choice::Export) => {
                self.export = self.job();
                ui.show_file_dialog(
                    "pdf-print-export",
                    cpui::FileDialog::save_file()
                        .title(tr("导出打印版 PDF"))
                        .file_name(format!(
                            "{}-print.pdf",
                            Path::new(&self.source.title)
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                        ))
                        .filter("PDF", &["pdf"]),
                );
            }
            None => {}
        }
        None
    }

    fn job(&self) -> Option<Job> {
        let (pages, _, _) = self.planned.as_ref()?;
        Some(Job {
            source: self.source.clone(),
            pages: pages.clone(),
            settings: self.settings.clone(),
            grayscale: self.grayscale,
        })
    }

    fn form(&mut self, ui: &mut Ui<'_>) -> bool {
        ui.tabs(
            &mut self.style,
            &[(0, tr("页面大小")), (1, tr("一张多页")), (2, tr("小册子"))],
        )
        .line();
        ui.row().w_fill().gap(5).children(|ui| {
            ui.text(tr("页码")).muted();
            ui.text_input(&mut self.ranges)
                .w_fill()
                .placeholder("1–3, 5")
                .aria_label(tr("打印页码"));
            if ui.button(tr("当前页")).small().ghost().clicked() {
                self.ranges = self.source.current.to_string();
            }
            if ui.button(tr("全部")).small().ghost().clicked() {
                self.ranges = format!("1-{}", self.source.last);
            }
        });
        ui.flow().w_fill().gap(7).children(|ui| {
            ui.select(
                &mut self.settings.paper,
                &[
                    (Paper::A4, "A4"),
                    (Paper::Letter, "Letter"),
                    (Paper::Original, tr("原页大小")),
                ],
            )
            .w(116)
            .aria_label(tr("纸张"));
            ui.select(
                &mut self.settings.direction,
                &[
                    (Direction::Auto, tr("自动方向")),
                    (Direction::Portrait, tr("纵向")),
                    (Direction::Landscape, tr("横向")),
                ],
            )
            .w(108)
            .aria_label(tr("纸张方向"));
            ui.select(
                &mut self.parity,
                &[(0, tr("奇偶页")), (1, tr("奇数页")), (2, tr("偶数页"))],
            )
            .w(95)
            .aria_label(tr("奇偶页"));
        });
        ui.flow().w_fill().gap(7).children(|ui| {
            ui.text(tr("边距 mm")).muted();
            ui.number_input(&mut self.settings.margin_mm, 0. ..=40.)
                .decimals(1)
                .step(1.)
                .w(80)
                .aria_label(tr("页边距"));
            ui.checkbox(&mut self.reverse, tr("逆序"));
            ui.checkbox(&mut self.settings.center, tr("居中"));
            ui.checkbox(&mut self.settings.rotate, tr("自动旋转"));
            ui.checkbox(&mut self.grayscale, tr("灰度打印"));
        });
        match self.style {
            1 => {
                ui.flow().w_fill().gap(6).children(|ui| {
                    ui.text(tr("列")).muted();
                    ui.number_input(&mut self.columns, 1..=8)
                        .w(70)
                        .aria_label(tr("列数"));
                    ui.text(tr("行")).muted();
                    ui.number_input(&mut self.rows, 1..=8)
                        .w(70)
                        .aria_label(tr("行数"));
                    ui.checkbox(&mut self.settings.border, tr("边框"));
                });
                ui.select(
                    &mut self.order,
                    &[
                        (Order::Rows, tr("先横后纵，从左到右")),
                        (Order::RowsRight, tr("先横后纵，从右到左")),
                        (Order::Columns, tr("先纵后横，从左到右")),
                        (Order::ColumnsRight, tr("先纵后横，从右到左")),
                    ],
                )
                .w(215)
                .aria_label(tr("页面顺序"));
                self.settings.mode = Mode::Multiple {
                    columns: self.columns,
                    rows: self.rows,
                    order: self.order,
                };
            }
            2 => {
                ui.row().gap(7).children(|ui| {
                    ui.select(
                        &mut self.faces,
                        &[
                            (Faces::Both, tr("正面和背面")),
                            (Faces::Fronts, tr("仅正面")),
                            (Faces::Backs, tr("仅背面")),
                        ],
                    )
                    .w(130)
                    .aria_label(tr("小册子纸面"));
                    ui.select(
                        &mut self.right_binding,
                        &[(false, tr("左侧装订")), (true, tr("右侧装订"))],
                    )
                    .w(125)
                    .aria_label(tr("装订方向"));
                });
                self.settings.mode = Mode::Booklet {
                    right_binding: self.right_binding,
                    faces: self.faces,
                };
            }
            _ => {
                ui.row().gap(7).children(|ui| {
                    ui.select(
                        &mut self.scaling,
                        &[
                            (0, tr("适合纸张")),
                            (1, tr("实际大小")),
                            (2, tr("仅缩小")),
                            (3, tr("自定义比例")),
                        ],
                    )
                    .w(135)
                    .aria_label(tr("打印缩放"));
                    if self.scaling == 3 {
                        ui.number_input(&mut self.percent, 1. ..=1000.)
                            .step(1.)
                            .w(100)
                            .aria_label(tr("比例"));
                        ui.text("%");
                    }
                });
                self.settings.mode = Mode::Single;
            }
        }
        self.settings.scale = match self.scaling {
            1 => Scale::Actual,
            2 => Scale::Shrink,
            3 => Scale::Percent(self.percent),
            _ => Scale::Fit,
        };
        ui.checkbox(&mut self.watermark, tr("水印"));
        if self.watermark {
            ui.text_input(&mut self.mark_text)
                .w_fill()
                .aria_label(tr("水印文字"));
            ui.flow().w_fill().gap(8).children(|ui| {
                ui.text_input(&mut self.mark_color)
                    .w(91)
                    .aria_label(tr("水印颜色"))
                    .placeholder("#646b74");
                ui.number_input(&mut self.mark_opacity, 1..=100)
                    .w(85)
                    .aria_label(tr("水印不透明度"));
                ui.text("%").muted();
                ui.checkbox(&mut self.mark_diagonal, tr("斜向"));
            });
            let color = self.mark_color.trim().trim_start_matches('#');
            let Some(color) = u32::from_str_radix(color, 16)
                .ok()
                .filter(|_| color.len() == 6)
            else {
                ui.text(tr("请输入六位十六进制水印颜色。"));
                return false;
            };
            if self.mark_text.trim().is_empty() || self.mark_text.chars().count() > 120 {
                ui.text(tr("水印文字须为 1–120 个字符。"));
                return false;
            }
            self.settings.watermark = Some(Watermark {
                text: self.mark_text.clone(),
                color: [(color >> 16) as u8, (color >> 8) as u8, color as u8],
                opacity: self.mark_opacity,
                diagonal: self.mark_diagonal,
            });
        } else {
            self.settings.watermark = None;
        }
        let result = select_pages(&self.ranges, self.source.last, self.parity, self.reverse);
        match result {
            Ok(pages) => self.plan(ui, pages),
            Err(error) => {
                self.planned = None;
                ui.text(error);
                false
            }
        }
    }

    fn plan(&mut self, ui: &mut Ui<'_>, pages: Vec<usize>) -> bool {
        if self
            .planned
            .as_ref()
            .is_none_or(|(previous, mode, _)| *previous != pages || *mode != self.settings.mode)
        {
            let sides = match self.settings.arrange(&pages) {
                Ok(sides) => sides,
                Err(error) => {
                    self.planned = None;
                    ui.text(error);
                    return false;
                }
            };
            self.planned = Some((pages, self.settings.mode, sides));
            self.side = 0;
        }
        true
    }

    fn paper(&mut self, ui: &mut Ui<'_>, valid: bool, width: f32, height: f32) -> bool {
        let theme = ui.theme();
        let planned = self.planned.as_ref().filter(|_| valid);
        let count = planned.map_or(0, |(_, _, sides)| sides.len());
        ui.row().w_fill().gap(7).children(|ui| {
            ui.text(tr("打印预览")).w_fill().font_semibold();
            if count > 0 {
                let mut side = self.side + 1;
                ui.number_input(&mut side, 1..=count)
                    .w(68)
                    .aria_label(tr("纸面编号"));
                self.side = side - 1;
                ui.text(format!("/ {count}")).text_sm().muted();
            }
        });
        let inner = (width - 24., height - 24.);
        let scale = ui.scale_factor().clamp(1., 3.);
        let result = planned.and_then(|(pages, _, sides)| {
            self.preview.image(
                ui,
                &self.source,
                PreviewRequest {
                    first: pages[0],
                    side: sides[self.side].clone(),
                    settings: self.settings.clone(),
                    grayscale: self.grayscale,
                    bounds: (
                        (inner.0 * scale).ceil() as u32,
                        (inner.1 * scale).ceil() as u32,
                    ),
                },
            )
        });
        ui.column()
            .w_fill()
            .h(height)
            .p(10)
            .center()
            .rounded(6)
            .bg(theme.muted)
            .children(|ui| match result {
                Some(Ok(image)) => {
                    let (w, h) = image.size();
                    let zoom = (inner.0 / w as f32).min(inner.1 / h as f32);
                    ui.column().border(1., theme.border_strong).children(|ui| {
                        ui.image(image)
                            .size(w as f32 * zoom, h as f32 * zoom)
                            .alt(localized!(
                                "第 {} 张纸面的打印预览",
                                "Print preview for sheet {}",
                                "第 {} 張紙面的列印預覽",
                                self.side + 1
                            ));
                    });
                    true
                }
                Some(Err(error)) => {
                    ui.text(localized!(
                        "无法生成打印预览 · {error}",
                        "Could not generate print preview · {error}",
                        "無法生成列印預覽 · {error}"
                    ))
                    .w_fill()
                    .muted();
                    false
                }
                None => {
                    ui.text(if valid {
                        tr("正在生成打印预览…")
                    } else {
                        tr("请检查打印设置。")
                    })
                    .muted();
                    false
                }
            })
    }
}

fn select_pages(
    ranges: &str,
    count: usize,
    parity: u8,
    reverse: bool,
) -> Result<Vec<usize>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut pages: Vec<_> = crate::pdf_pages::ranges(ranges, count)?
        .into_iter()
        .flatten()
        .filter(|n| parity == 0 || n % 2 == usize::from(parity == 2))
        .filter(|n| seen.insert(*n))
        .collect();
    if pages.is_empty() {
        return Err(tr("所选范围没有可打印页面。").into());
    }
    if reverse {
        pages.reverse();
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::select_pages;

    #[test]
    fn ranges_validate_filter_deduplicate_and_reverse() {
        assert_eq!(
            select_pages("1–3， 3, 5-8", 8, 1, true).unwrap(),
            vec![6, 4, 2, 0]
        );
        assert!(select_pages("0, 2", 3, 0, false).is_err());
        assert!(select_pages("1", 3, 2, false).is_err());
        assert!(select_pages("4-2", 5, 0, false).is_err());
        assert_eq!(
            select_pages("5, 1-3, 2", 5, 0, false).unwrap(),
            vec![4, 0, 1, 2]
        );
    }
}

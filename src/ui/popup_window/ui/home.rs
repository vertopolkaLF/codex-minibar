//! Home page: reorderable provider widgets and the Usage Stats summary.

use std::{collections::HashMap, f32::consts::PI, rc::Rc};

use gpui::{
    AnyElement, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, point, px, relative,
};

use super::{
    components::{self, caption, card, nowrap},
    root::{PopupRoot, SnapshotSlot, eid},
    theme::Palette,
};
use crate::providers::instances::ProviderId;
use crate::providers::registry::ProviderKind;
use crate::settings::choice::Choice;
use crate::ui::gui::{color::HslaExt, fx};
use crate::ui::popup_window::{home_gallery, model::*, *};
use crate::usage::overview::UsageBucket;

pub(super) const COLUMN_GAP: f32 = 20.0;
pub(super) const WIDGET_GRIP_WIDTH: f32 = 32.0;
pub(super) const WIDGET_REMOVE_WIDTH: f32 = 26.0;
const HEADING_TOP: f32 = 8.0;

pub(super) fn widget_edit_controls_width(can_reorder: bool) -> f32 {
    WIDGET_REMOVE_WIDTH + if can_reorder { WIDGET_GRIP_WIDTH } else { 0.0 }
}

/// Payload carried while a Home widget is dragged.
#[derive(Clone)]
pub(super) struct WidgetDrag {
    pub(super) widget: HomeWidgetId,
    pub(super) label: SharedString,
    pub(super) palette: Palette,
    pub(super) source_window: gpui::WindowId,
}

impl Render for WidgetDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if window.window_handle().window_id() != self.source_window
            || super::drag_bridge::is_over_gallery()
        {
            return div();
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(self.palette.solid_background.opacity(0.94))
            .border_1()
            .border_color(self.palette.accent.opacity(0.6))
            .shadow_md()
            .font_family(self.palette.font_family.clone())
            .child(crate::ui::gui::mark::icon(
                "fluent-drag",
                14.0,
                self.palette.chrome_icon,
            ))
            .child(components::body_strong(
                self.label.clone(),
                self.palette.text_primary,
            ))
    }
}

/// Owner of an editable Home card brick: either a single account or a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HomeBrickTarget {
    Provider(ProviderId),
    Group {
        driver: ProviderKind,
        group_name: Option<String>,
    },
}

impl HomeBrickTarget {
    pub(super) fn driver(&self) -> ProviderKind {
        match self {
            Self::Provider(provider) => provider.kind(),
            Self::Group { driver, .. } => *driver,
        }
    }

    pub(super) fn scope_id(&self) -> String {
        match self {
            Self::Provider(provider) => provider.id().to_owned(),
            Self::Group { driver, group_name } => {
                HomeWidgetId::group(*driver, group_name.as_deref()).0
            }
        }
    }
}

/// Payload carried while an individual Home card brick is dragged out to remove.
#[derive(Clone)]
pub(super) struct BrickDrag {
    pub(super) target: HomeBrickTarget,
    pub(super) brick_id: String,
    pub(super) label: SharedString,
    pub(super) palette: Palette,
    pub(super) source_window: gpui::WindowId,
}

impl Render for BrickDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if window.window_handle().window_id() != self.source_window
            || super::drag_bridge::is_over_gallery()
        {
            return div();
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(self.palette.solid_background.opacity(0.94))
            .border_1()
            .border_color(self.palette.accent.opacity(0.6))
            .shadow_md()
            .font_family(self.palette.font_family.clone())
            .child(crate::ui::gui::mark::icon(
                "fluent-drag",
                14.0,
                self.palette.chrome_icon,
            ))
            .child(components::body_strong(
                self.label.clone(),
                self.palette.text_primary,
            ))
    }
}

/// Live hover state while dragging a catalog widget from the Gallery onto Home.
#[derive(Clone, Debug)]
pub(super) struct GalleryDropHover {
    pub(super) item: home_gallery::HomeCatalogItem,
    pub(super) label: SharedString,
    pub(super) position: Point<Pixels>,
    pub(super) target_widget: Option<HomeWidgetId>,
    pub(super) target_column: Option<usize>,
}

impl PopupRoot {
    pub(super) fn widget_grip_reveal(&mut self, widget: &HomeWidgetId) -> f32 {
        self.fx.toggle(
            fx::key(("widget-grip", widget.id())),
            self.home_editing,
            fx::FAST,
        )
    }

    /// Heading trailing content plus edit-mode controls (remove button and, when
    /// multiple blocks exist, the reorder grip).
    pub(super) fn with_widget_grip(
        &mut self,
        trailing: gpui::Div,
        widget: HomeWidgetId,
        can_reorder: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let reveal = self.widget_grip_reveal(&widget);
        self.with_widget_grip_revealed(trailing, widget, can_reorder, reveal, window, cx)
    }

    pub(super) fn with_widget_grip_revealed(
        &mut self,
        trailing: gpui::Div,
        widget: HomeWidgetId,
        can_reorder: bool,
        reveal: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let show_grip = can_reorder || super::drag_bridge::supports_cross_window_drag(cx);
        // Keep trailing at its natural (or fixed) width instead of flex_1(),
        // so it stays flush against the end ahead of the controls.
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .child(trailing.min_w_0());
        if reveal < 0.001 {
            return row;
        }
        let mut controls = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w(px(widget_edit_controls_width(show_grip) * reveal))
            .overflow_hidden()
            .opacity(reveal)
            .child(self.widget_remove_button(widget.clone(), cx));
        if show_grip {
            controls = controls.child(self.widget_drag_handle(widget, window, cx));
        }
        row.child(controls)
    }

    fn widget_remove_button(&mut self, widget: HomeWidgetId, cx: &mut Context<Self>) -> AnyElement {
        let hover_id = fx::key(("widget-remove", widget.id()));
        let hover = self.fx.toggle(
            fx::key(("widget-remove-fx", widget.id())),
            self.hovered(hover_id),
            fx::FASTER,
        );
        let palette = &self.palette;
        div()
            .id(eid(format!("widget-remove-{}", widget.id())))
            .size(px(22.0))
            .rounded(px(palette.control_radius))
            .bg(palette.critical_background.opacity(hover * 0.85))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_hover(self.hover_listener(
                hover_id,
                Some(crate::i18n::tr("home-widget-remove").into()),
                cx,
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.remove_home_section(widget.clone(), cx);
            }))
            .child(crate::ui::gui::mark::icon(
                "fluent-dismiss",
                12.0,
                palette.chrome_icon.mix(palette.critical, hover),
            ))
            .into_any_element()
    }

    fn widget_drag_handle(
        &mut self,
        widget: HomeWidgetId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover_id = fx::key(("drag-handle", widget.id()));
        let active = self.widget_drag.as_ref() == Some(&widget);
        let grip = self.drag_grip(hover_id, active);
        let drag = WidgetDrag {
            widget: widget.clone(),
            label: home_widget_label(&self.ui, &widget).into(),
            palette: self.palette.clone(),
            source_window: window.window_handle().window_id(),
        };
        let root = cx.entity();
        div()
            .id(eid(format!("drag-handle-{}", widget.id())))
            .on_hover(self.hover_listener(
                hover_id,
                Some(crate::i18n::tr("drag-to-reorder").into()),
                cx,
            ))
            .on_drag(drag, move |drag, _, _, cx| {
                let widget = drag.widget.clone();
                root.update(cx, |root, cx| {
                    root.widget_drag = Some(widget);
                    root.tip = None;
                    cx.notify();
                });
                cx.new(|_| drag.clone())
            })
            .child(grip)
            .into_any_element()
    }

    pub(super) fn render_home(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let gap = self.card_gap();
        let ui = Rc::clone(&self.ui);
        let limits = Rc::clone(&self.limits);
        let forced_resets = Rc::clone(&self.forced_resets);
        let provider_statuses = Rc::clone(&self.provider_statuses);
        let show_tabs = self.show_provider_tabs();
        let show_spend = show_total_spend(&ui) && show_tabs;
        let widgets = visible_home_widgets(&ui, show_spend);
        let two_columns = self.two_columns();
        {
            let mut measured = self.widget_bounds.borrow_mut();
            measured.widgets.retain(|id, _| widgets.contains(id));
            if !two_columns {
                measured.columns[1] = None;
            }
        }
        if widgets.is_empty() && model::any_provider_enabled(&ui) {
            let palette = self.palette.clone();
            let hovered = self.gallery_drag_over.is_some();
            let highlight = self
                .fx
                .toggle(fx::key("home-empty-drop"), hovered, fx::FASTER);
            let btn_hover_id = fx::key("home-empty-edit-btn");
            let btn_hover = self.fx.toggle(
                fx::key("home-empty-edit-btn-fx"),
                self.hovered(btn_hover_id),
                fx::FASTER,
            );
            let mut empty_card = card(&palette)
                .px(px(16.0))
                .py(px(20.0))
                .border_color(if hovered {
                    palette.accent.alpha(0.65 + 0.35 * highlight)
                } else {
                    palette.card_stroke
                })
                .bg(palette
                    .card_background
                    .mix(palette.accent.alpha(0.08), highlight))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(crate::ui::gui::mark::icon(
                    "fluent-home",
                    20.0,
                    palette.accent_text,
                ))
                .child(components::body_strong(
                    crate::i18n::tr("home-empty-title"),
                    palette.text_primary,
                ))
                .child(caption(
                    crate::i18n::tr("home-empty-hint"),
                    palette.text_tertiary,
                ));
            if !self.home_editing {
                empty_card = empty_card.child(
                    div()
                        .id("home-empty-edit-button")
                        .mt(px(4.0))
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(palette.control_radius))
                        .bg(palette.accent.alpha(0.14 + 0.14 * btn_hover))
                        .border_1()
                        .border_color(palette.accent.alpha(0.45 + 0.3 * btn_hover))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .on_hover(self.hover_listener(btn_hover_id, None, cx))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.set_home_editing(true, cx);
                        }))
                        .child(crate::ui::gui::mark::icon(
                            "fluent-edit",
                            12.0,
                            palette.accent_text,
                        ))
                        .child(components::caption_strong(
                            crate::i18n::tr("edit-home"),
                            palette.accent_text,
                        )),
                );
            }
            return vec![
                self.measured_column(None, vec![empty_card.into_any_element()])
                    .into_any_element(),
            ];
        }
        let right_column = home_widget_right_column(&ui, show_spend);
        let can_reorder = widgets.len() > 1 || two_columns;
        let has_gallery_drag = self.gallery_drag_over.is_some();
        let gallery_target_empty = self
            .gallery_drag_over
            .as_ref()
            .is_some_and(|hover| hover.target_widget.is_none());
        let mut columns: [Vec<AnyElement>; 2] = [Vec::new(), Vec::new()];
        let mut placed = [0usize; 2];
        for widget in &widgets {
            let widget = widget.clone();
            let column = if two_columns {
                usize::from(right_column.contains(&widget))
            } else {
                0
            };
            let is_first = placed[column] == 0;
            let section = if widget.is_total_spend() {
                Some(self.render_total_spend(is_first, can_reorder, window, cx))
            } else if let Some(anchor) = model::home_widget_group_anchor(&ui, &widget) {
                Some(self.group_overview(
                    anchor,
                    Some(widget.clone()),
                    is_first,
                    can_reorder,
                    PopupSurface::HomeTab,
                    window,
                    cx,
                ))
            } else {
                model::home_widget_provider(&ui, &widget).map(|provider| {
                    let options = self.card_options(
                        &ui,
                        &provider_statuses,
                        provider,
                        PopupSurface::HomeTab,
                        can_reorder,
                    );
                    let cards = provider_cards(
                        provider,
                        is_first,
                        true,
                        limits.get(provider),
                        &forced_resets,
                        &options,
                    );
                    let layout = ui.home_card_layout(provider);
                    let has_limits = cards.iter().any(Card::has_limits);
                    let mut body = self.render_home_cards(provider, &cards, layout, window, cx);
                    let heading = body.drain(..1.min(body.len())).collect::<Vec<_>>();
                    // A changed layout fades in instead of popping.
                    let fade = self.fx.value(
                        fx::key(("card-layout-fade", provider.id())),
                        1.0,
                        fx::NORMAL,
                    );
                    let mut content = div().flex().flex_col();
                    if let Some(picker) =
                        self.card_layout_picker(provider, layout, has_limits, window, cx)
                    {
                        content = content.child(picker);
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(gap))
                        // Names the provider for the popup's context menu.
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |this, _, _, _| this.context_target = Some(provider)),
                        )
                        .children(heading)
                        .child(
                            content.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(gap))
                                    .opacity(fade)
                                    .children(body),
                            ),
                        )
                        .into_any_element()
                })
            };
            let Some(section) = section else {
                continue;
            };
            placed[column] += 1;
            let section = self.widget_drop_target(
                widget,
                section,
                two_columns.then_some(column),
                can_reorder,
                cx,
            );
            columns[column].push(section);
        }

        if !two_columns {
            let [mut single, _] = columns;
            let drop_reveal = self.fx.toggle(
                fx::key("single-col-gallery-drop-reveal"),
                has_gallery_drag && !single.is_empty(),
                fx::FAST,
            );
            if drop_reveal >= 0.001 {
                let palette = &self.palette;
                let highlight = self.fx.toggle(
                    fx::key("single-col-gallery-drop"),
                    gallery_target_empty,
                    fx::FASTER,
                );
                single.push(
                    div()
                        .h(px(34.0 * drop_reveal))
                        .overflow_hidden()
                        .opacity(drop_reveal)
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(
                            palette
                                .accent
                                .alpha(drop_reveal * (0.55 + 0.45 * highlight)),
                        )
                        .bg(palette.accent.alpha(0.08 * highlight))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(caption(
                            crate::i18n::tr("home-widget-drop-to-add"),
                            palette.text_tertiary.alpha(drop_reveal),
                        ))
                        .into_any_element(),
                );
            }
            return vec![self.measured_column(None, single).into_any_element()];
        }
        let [left, right] = columns;
        let left = self.home_column(0, left, cx);
        let right = self.home_column(1, right, cx);
        vec![
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(COLUMN_GAP))
                .w_full()
                .child(div().flex_1().min_w_0().child(left))
                .child(div().flex_1().min_w_0().child(right))
                .into_any_element(),
        ]
    }

    /// Edit-mode row choosing how a provider widget lays out its quota
    /// windows. It folds open under the heading while Home is being edited.
    fn card_layout_picker(
        &mut self,
        provider: ProviderId,
        layout: HomeCardLayout,
        available: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let gap = self.card_gap();
        let picker_height = 28.0 + gap;
        let reveal = self.fx.toggle(
            fx::key(("card-layout-picker", provider.id())),
            self.home_editing && available,
            fx::FAST,
        );
        if reveal < 0.001 {
            return None;
        }
        let layouts = HomeCardLayout::ALL;
        let labels = [
            "home-card-layout-cards",
            "home-card-layout-lines",
            "home-card-layout-rings",
            "home-card-layout-tiles",
            "home-card-layout-classic",
        ]
        .into_iter()
        .map(|key| SharedString::from(crate::i18n::tr(key)))
        .collect();
        let selector = self.segmented_control_compact(
            fx::key(("card-layout", provider.id())),
            labels,
            layouts.iter().position(|item| *item == layout).unwrap_or(0),
            move |this, index, cx| {
                let next = layouts[index];
                if this.ui.home_card_layout(provider) == next {
                    return;
                }
                this.fx
                    .snap(fx::key(("card-layout-fade", provider.id())), 0.0);
                this.persist(cx, move |settings| {
                    set_card_layout(&mut settings.popup_home_card_layouts, provider.id(), next);
                });
            },
            window,
            cx,
        );
        let palette = &self.palette;
        Some(
            div()
                .flex_none()
                .overflow_hidden()
                .h(px(picker_height * reveal))
                .opacity(reveal)
                .child(
                    components::split_row(
                        nowrap(caption(
                            crate::i18n::tr("home-card-layout"),
                            palette.text_tertiary,
                        )),
                        selector,
                    )
                    .px(px(4.0)),
                )
                .into_any_element(),
        )
    }

    /// A column's sections, recording the column origin for reorder motion.
    fn measured_column(&mut self, column: Option<usize>, sections: Vec<AnyElement>) -> gpui::Div {
        let gap = self.card_gap();
        let bounds = Rc::clone(&self.widget_bounds);
        let slot = column.unwrap_or(0);
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(gap))
            .w_full()
            .children(sections)
            .child(
                canvas(
                    move |area, _, _| {
                        bounds.borrow_mut().columns[slot] = Some(area);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }

    /// A Home column stays a drop target when empty and below its last block.
    fn home_column(
        &mut self,
        column: usize,
        mut sections: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let widget_dragging = self.widget_drag.is_some();
        let gallery_dragging = self.gallery_drag_over.is_some();
        let dragging = widget_dragging || gallery_dragging;
        let reveal = self
            .fx
            .toggle(fx::key(("drop-zone", column)), dragging, fx::FAST);
        if sections.is_empty() || reveal >= 0.001 {
            let palette = self.palette.clone();
            let widget_over = self.widget_drop.as_ref()
                == self
                    .widget_drag
                    .as_ref()
                    .map(|widget| (widget.clone(), Some(column)))
                    .as_ref();
            let gallery_over = self.gallery_drag_over.as_ref().is_some_and(|hover| {
                hover.target_widget.is_none() && hover.target_column == Some(column)
            });
            let over = widget_over || gallery_over;
            let highlight = self
                .fx
                .toggle(fx::key(("drop-zone-over", column)), over, fx::FASTER);
            let label = if gallery_dragging {
                crate::i18n::tr("home-widget-drop-to-add")
            } else if widget_dragging {
                crate::i18n::tr("drop-here")
            } else {
                ""
            };
            let height = if sections.is_empty() {
                80.0
            } else {
                32.0 * reveal
            };
            sections.push(
                div()
                    .id(eid(format!("column-drop-{column}")))
                    .h(px(height))
                    .overflow_hidden()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(palette.accent.alpha(reveal * (0.55 + 0.45 * highlight)))
                    .bg(palette.accent.alpha(0.08 * highlight))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(caption(label, palette.text_tertiary.alpha(reveal)))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<WidgetDrag>, _, cx| {
                            if event.bounds.contains(&event.event.position)
                                && !super::drag_bridge::is_over_gallery()
                            {
                                let next = Some((event.drag(cx).widget.clone(), Some(column)));
                                if this.widget_drop != next {
                                    this.widget_drop = next;
                                    cx.notify();
                                }
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |this, drag: &WidgetDrag, _, cx| {
                        this.commit_widget_drop(
                            drag.widget.clone(),
                            drag.widget.clone(),
                            Some(column),
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
        self.measured_column(Some(column), sections)
    }

    fn widget_drop_target(
        &mut self,
        widget: HomeWidgetId,
        section: AnyElement,
        column: Option<usize>,
        can_reorder: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.palette.clone();
        let active = self.widget_drag.as_ref() == Some(&widget);
        let widget_over = self.widget_drag.is_some()
            && !active
            && self.widget_drop.as_ref().map(|(target, _)| target) == Some(&widget);
        let gallery_over = self
            .gallery_drag_over
            .as_ref()
            .is_some_and(|hover| hover.target_widget.as_ref() == Some(&widget));
        let over = widget_over || gallery_over;
        let outline = self
            .fx
            .toggle(fx::key(("widget-outline", widget.id())), over, fx::FASTER);
        let dim = self
            .fx
            .toggle(fx::key(("widget-dim", widget.id())), active, fx::FAST);
        let dx = self
            .fx
            .value(fx::key(("widget-dx", widget.id())), 0.0, fx::NORMAL);
        let dy = self
            .fx
            .value(fx::key(("widget-dy", widget.id())), 0.0, fx::NORMAL);
        let bounds = Rc::clone(&self.widget_bounds);
        let measured_widget = widget.clone();
        let hover_widget = widget.clone();
        let mut element = div()
            .id(eid(format!("widget-{}", widget.id())))
            .relative()
            .left(px(dx))
            .top(px(dy))
            .opacity(1.0 - 0.45 * dim)
            .child(section)
            .child(
                canvas(
                    move |area, _, _| {
                        bounds
                            .borrow_mut()
                            .widgets
                            .insert(measured_widget.clone(), area);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        if can_reorder {
            element = element
                .on_drag_move(
                    cx.listener(move |this, event: &DragMoveEvent<WidgetDrag>, _, cx| {
                        if event.bounds.contains(&event.event.position)
                            && !super::drag_bridge::is_over_gallery()
                        {
                            let next = Some((hover_widget.clone(), column));
                            if this.widget_drop != next {
                                this.widget_drop = next;
                                cx.notify();
                            }
                        }
                    }),
                )
                .on_drop(cx.listener(move |this, drag: &WidgetDrag, _, cx| {
                    this.commit_widget_drop(drag.widget.clone(), widget.clone(), column, cx);
                }));
        }
        if outline > 0.001 {
            element = element.child(
                div()
                    .absolute()
                    .inset(px(-3.0))
                    .rounded(px(palette.card_radius))
                    .border_1()
                    .border_color(palette.accent.alpha(outline)),
            );
        }
        element.into_any_element()
    }

    fn resolve_gallery_drop_target(
        &self,
        position: Point<Pixels>,
    ) -> (Option<HomeWidgetId>, Option<usize>) {
        let measured = self.widget_bounds.borrow();
        let two_columns = self.two_columns();
        let target_column = two_columns.then(|| {
            if let Some(right) = measured.columns[1]
                && position.x >= right.origin.x
            {
                return 1;
            }
            if let (Some(left), Some(right)) = (measured.columns[0], measured.columns[1]) {
                let mid =
                    (f32::from(left.origin.x + left.size.width) + f32::from(right.origin.x)) * 0.5;
                if f32::from(position.x) >= mid {
                    return 1;
                }
            }
            0
        });
        let top_y = f32::from(self.capsule_origin.y)
            + if self.host.placement.top {
                self.chrome_height()
            } else {
                0.0
            };
        let bottom_y = f32::from(self.capsule_origin.y) + self.capsule_size.1
            - if self.host.placement.top {
                0.0
            } else {
                self.chrome_height()
            };
        let in_content_viewport =
            f32::from(position.y) >= top_y && f32::from(position.y) <= bottom_y;
        let target_widget = in_content_viewport
            .then(|| {
                measured
                    .widgets
                    .iter()
                    .find(|(_, bounds)| bounds.contains(&position))
                    .map(|(widget, _)| widget.clone())
            })
            .flatten();
        let resolved_column = if let (Some(target), true) = (&target_widget, two_columns) {
            let show_spend = show_total_spend(&self.ui) && self.show_provider_tabs();
            let right = home_widget_right_column(&self.ui, show_spend);
            Some(usize::from(right.contains(target)))
        } else {
            target_column
        };
        (target_widget, resolved_column)
    }

    pub(crate) fn set_gallery_drag_hover(
        &mut self,
        hover: Option<(home_gallery::HomeCatalogItem, SharedString, Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        let next = hover.map(|(item, label, position)| {
            let (target_widget, target_column) = self.resolve_gallery_drop_target(position);
            GalleryDropHover {
                item,
                label,
                position,
                target_widget,
                target_column,
            }
        });
        let changed = match (&self.gallery_drag_over, &next) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                a.item != b.item
                    || a.position != b.position
                    || a.target_widget != b.target_widget
                    || a.target_column != b.target_column
            }
            _ => true,
        };
        if changed {
            self.gallery_drag_over = next;
            cx.notify();
        }
    }

    fn apply_gallery_mutation(&mut self, cx: &mut Context<Self>, edit: impl Fn(&mut Settings)) {
        let mut preview = (*self.ui.settings).clone();
        edit(&mut preview);
        preview.normalize_all();
        let show_spend = preview.usage_stats_enabled
            && preview.show_total_spend_on_all_tab
            && preview
                .instances
                .iter()
                .filter(|instance| {
                    instance.enabled
                        && instance.in_usage_overview
                        && crate::providers::registry::descriptor(instance.driver)
                            .include_in_total_spend
                        && self.ui.usage_stats_provider_enabled(instance.provider_id())
                })
                .count()
                > 1
            && show_provider_tabs_for_settings(&preview);
        let order = home_widget_order_for_settings(&preview);
        let right = home_widget_right_column_for_settings(&preview, show_spend);
        self.animate_widget_reflow(&order, &right);
        self.persist(cx, edit);
    }

    pub(crate) fn commit_gallery_drop(
        &mut self,
        item: home_gallery::HomeCatalogItem,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.gallery_drag_over = None;
        let (target_widget, target_column) = self.resolve_gallery_drop_target(position);
        let limits = Rc::clone(&self.limits);
        self.apply_gallery_mutation(cx, move |settings| {
            home_gallery::add_catalog_item_to_home(
                settings,
                Some(limits.as_ref()),
                &item,
                target_widget.as_ref(),
                target_column,
            );
        });
    }

    pub(crate) fn add_gallery_item(
        &mut self,
        item: home_gallery::HomeCatalogItem,
        cx: &mut Context<Self>,
    ) {
        self.gallery_drag_over = None;
        let limits = Rc::clone(&self.limits);
        self.apply_gallery_mutation(cx, move |settings| {
            home_gallery::add_catalog_item_to_home(
                settings,
                Some(limits.as_ref()),
                &item,
                None,
                None,
            );
        });
    }

    pub(super) fn remove_home_brick(
        &mut self,
        target: HomeBrickTarget,
        brick_id: String,
        cx: &mut Context<Self>,
    ) {
        self.brick_drag = None;
        let limits = Rc::clone(&self.limits);
        self.apply_gallery_mutation(cx, move |settings| match &target {
            HomeBrickTarget::Provider(provider) => {
                home_gallery::remove_brick_from_home(
                    settings,
                    Some(limits.get(*provider)),
                    *provider,
                    &brick_id,
                );
            }
            HomeBrickTarget::Group { driver, group_name } => {
                home_gallery::remove_group_brick_from_home(
                    settings,
                    Some(limits.as_ref()),
                    *driver,
                    group_name.as_deref(),
                    &brick_id,
                );
            }
        });
    }

    pub(crate) fn remove_home_section(&mut self, widget: HomeWidgetId, cx: &mut Context<Self>) {
        self.widget_drag = None;
        self.widget_drop = None;
        self.apply_gallery_mutation(cx, move |settings| {
            home_gallery::remove_section_from_home(settings, &widget);
        });
    }

    fn commit_widget_drop(
        &mut self,
        active: HomeWidgetId,
        over: HomeWidgetId,
        column: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.widget_drag = None;
        self.widget_drop = None;
        let Some((order, right)) = home_widget_drop_layout(
            &self.ui,
            &active,
            &over,
            column,
            show_total_spend(&self.ui) && self.show_provider_tabs(),
        ) else {
            cx.notify();
            return;
        };
        self.animate_widget_reflow(&order, &right);
        self.persist(cx, move |settings| {
            settings.popup_home_order = order.clone();
            settings.popup_home_right_column = Some(right.clone());
        });
    }

    /// FLIP: predict where each block lands in the new order (from the last
    /// measured heights) and glide it there from its old position, so the
    /// first frame of the new layout never jumps.
    fn animate_widget_reflow(&mut self, order: &[HomeWidgetId], right: &[HomeWidgetId]) {
        let gap = self.card_gap();
        if !self.fx.enabled() {
            return;
        }
        let measured = self.widget_bounds.borrow();
        let two_columns = self.two_columns();
        let mut columns: [Vec<HomeWidgetId>; 2] = [Vec::new(), Vec::new()];
        for widget in order {
            if measured.widgets.contains_key(widget) {
                let column = if two_columns {
                    usize::from(right.contains(widget))
                } else {
                    0
                };
                columns[column].push(widget.clone());
            }
        }
        let mut targets: HashMap<HomeWidgetId, (f32, f32)> = HashMap::new();
        for (column, widgets) in columns.iter().enumerate() {
            let Some(origin) = measured.columns[column].or(measured.columns[0]) else {
                continue;
            };
            let x = f32::from(origin.origin.x);
            let mut y = f32::from(origin.origin.y);
            for (index, widget) in widgets.iter().enumerate() {
                let old = measured.widgets[widget];
                let was_first = old_is_first(&measured.widgets, old);
                let mut height = f32::from(old.size.height);
                // Headings drop their top margin when they lead a column.
                match (was_first, index == 0) {
                    (true, false) => height += HEADING_TOP,
                    (false, true) => height -= HEADING_TOP,
                    _ => {}
                }
                targets.insert(widget.clone(), (x, y));
                y += height + gap;
            }
        }
        let deltas = targets
            .into_iter()
            .map(|(widget, (x, y))| {
                let old = measured.widgets[&widget];
                (
                    widget,
                    f32::from(old.origin.x) - x,
                    f32::from(old.origin.y) - y,
                )
            })
            .collect::<Vec<_>>();
        drop(measured);
        for (widget, dx, dy) in deltas {
            self.fx.snap(fx::key(("widget-dx", widget.id())), dx);
            self.fx.snap(fx::key(("widget-dy", widget.id())), dy);
        }
        self.fx.mark_animating();
    }

    fn render_total_spend(
        &mut self,
        is_first: bool,
        can_reorder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = self.card_gap();
        let palette = self.palette.clone();
        let period = self.ui.settings.total_spend_period;
        let enabled = self.enabled_spend();
        let key = format!(
            "spend|{}|{:?}|{}|{}|{}|{}",
            self.ui.usage_revision,
            enabled,
            crate::store::codex_accounts::cached_current_id(),
            crate::platform::local_time::truncate_hour(Local::now()),
            period.key(),
            crate::i18n::current_language().index()
        );
        let snapshot = self.snapshot(
            SnapshotSlot::Spend,
            key,
            enabled,
            move |limits, enabled| {
                crate::usage::overview::total_spend_snapshot(limits, enabled, period)
            },
            cx,
        );
        let combine_map = crate::usage::overview::usage_bucket_map(&self.ui.settings);
        let entries = crate::usage::overview::spend_entries_with_groups(&snapshot, &combine_map);
        let total: u64 = entries
            .iter()
            .fold(0, |sum, (_, spend)| sum.saturating_add(*spend));

        let title_id = fx::key("usage-stats-title");
        let title_hover = self.fx.toggle(
            fx::key(("usage-stats-title-fx", title_id)),
            self.hovered(title_id),
            fx::TEXT_FADE,
        );
        let title = div()
            .id("usage-stats-title")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .on_hover(self.hover_listener(title_id, None, cx))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.navigate(PopupView::Usage, cx);
            }))
            .child(crate::ui::gui::mark::icon(
                "fluent-chart",
                16.0,
                palette.text_secondary.mix(palette.accent, title_hover),
            ))
            .child(nowrap(components::body_strong(
                crate::i18n::tr("home-usage-title"),
                palette.text_secondary.mix(palette.accent_text, title_hover),
            )));
        let periods = [
            TotalSpendPeriod::Today,
            TotalSpendPeriod::Yesterday,
            TotalSpendPeriod::ThirtyDays,
        ];
        let selector = self.segmented_control_compact(
            fx::key("spend-period"),
            periods
                .iter()
                .map(|item| SharedString::from(item.label()))
                .collect(),
            periods.iter().position(|item| *item == period).unwrap_or(2),
            move |this, index, cx| {
                let period = periods[index];
                if this.ui.settings.total_spend_period != period {
                    this.persist(cx, move |settings| settings.total_spend_period = period);
                }
            },
            window,
            cx,
        );
        let mut trailing = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(selector);
        trailing = self.with_widget_grip(
            trailing,
            HomeWidgetId::total_spend(),
            can_reorder,
            window,
            cx,
        );
        // Same row as provider headings so the drag grips line up.
        let heading = components::split_row(title, trailing)
            .px(px(4.0))
            .mt(px(if is_first { 0.0 } else { HEADING_TOP }))
            .mb(px(2.0));

        let initial_loading = self
            .snapshots
            .get(&SnapshotSlot::Spend)
            .is_some_and(|cache| cache.key.is_none() && cache.pending.is_some());
        let content = if initial_loading {
            // Pending data is not a zero-dollar result. Keep aggregation off
            // the UI thread without flashing a false total during opening.
            div()
                .h(px(112.0))
                .flex()
                .items_center()
                .justify_center()
                .child(caption(
                    crate::i18n::tr("loading-usage"),
                    palette.text_tertiary,
                ))
                .into_any_element()
        } else {
            match self.ui.settings.total_spend_presentation {
                TotalSpendPresentation::Donut => self.spend_donut_content(&entries, total, window),
                TotalSpendPresentation::ProgressBar => {
                    self.spend_hero_content(&entries, total, window)
                }
            }
        };
        let card_id = fx::key("usage-stats-card");
        let card_hover = self.fx.toggle(
            fx::key(("usage-stats-card-fx", card_id)),
            self.hovered(card_id),
            fx::FASTER,
        );
        let mut body = card(&palette)
            .id("usage-stats-card")
            .relative()
            .on_hover(self.hover_listener(card_id, None, cx))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.navigate(PopupView::Usage, cx);
            }));
        if let Some(layer) =
            components::hover_layer(&palette, card_hover, palette.card_radius - 1.0)
        {
            body = body.child(layer);
        }
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .child(heading)
            .child(body.child(div().relative().p(px(12.0)).child(content)))
            .into_any_element()
    }

    fn spend_hero_content(
        &mut self,
        entries: &[(UsageBucket, u64)],
        total: u64,
        window: &Window,
    ) -> AnyElement {
        const SCOPE: &str = "spend-cards";
        const COLUMNS: usize = 3;
        const TILE_HEIGHT: f32 = 40.0;
        const ROW_PITCH: f32 = TILE_HEIGHT + 16.0;
        let palette = self.palette.clone();
        let colored = self.ui.settings.use_colored_provider_icons;
        let slots = self.spend_slots(SCOPE, entries, COLUMNS);
        let rows = entries.len().div_ceil(COLUMNS) as f32;
        let height = self.fx.value(
            fx::key((SCOPE, "height")),
            (rows * ROW_PITCH - 16.0).max(0.0),
            fx::SETTLE,
        );
        // Tiles sit on animated grid cells so a new ranking slides each
        // provider to its new place.
        let mut tiles = div().relative().w_full().h(px(height));
        for ((bucket, spend), (column, row)) in entries.iter().zip(slots) {
            let amount = self.spend_amount(SCOPE, Some(bucket), *spend, 12.0, 16.0, window);
            let kind = bucket.kind();
            tiles = tiles.child(
                div()
                    .absolute()
                    .left(relative(column / COLUMNS as f32))
                    .top(px(row * ROW_PITCH))
                    .w(relative(1.0 / COLUMNS as f32))
                    .h(px(TILE_HEIGHT))
                    .pr(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(crate::ui::gui::mark::provider_mark(
                                crate::providers::registry::icon(kind),
                                16.0,
                                palette.provider_icon(kind, colored),
                                bucket.badge().as_ref(),
                                palette.plate(),
                            ))
                            .child(nowrap(components::body_strong(
                                bucket.label(),
                                palette.text_primary,
                            ))),
                    )
                    .child(amount),
            );
        }
        let total_label = self.spend_amount(SCOPE, None, total, 28.0, 36.0, window);
        let bar = self.share_bar(SCOPE, entries, total);
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(total_label)
                    .child(bar),
            )
            .child(tiles)
            .into_any_element()
    }

    fn spend_donut_content(
        &mut self,
        entries: &[(UsageBucket, u64)],
        total: u64,
        window: &Window,
    ) -> AnyElement {
        const SCOPE: &str = "spend-donut";
        const ROW_HEIGHT: f32 = 20.0;
        const ROW_PITCH: f32 = ROW_HEIGHT + 12.0;
        let palette = self.palette.clone();
        // The total sits in the ring's 68 DIP hole; long amounts shrink
        // (text width scales linearly with size) instead of moving out.
        let label_width = crate::ui::gui::measure_text(
            window.text_system(),
            palette.font_family.clone(),
            18.0,
            gpui::FontWeight::SEMIBOLD,
            &crate::format::currency::format(total),
        );
        let label_size = if label_width > DONUT_LABEL_WIDTH {
            ((18.0 * DONUT_LABEL_WIDTH / label_width) * 2.0).floor() / 2.0
        } else {
            18.0
        }
        .max(9.0);
        let label_size = self
            .fx
            .value(fx::key((SCOPE, "label-size")), label_size, fx::SETTLE);
        let total_label = self.spend_amount(
            SCOPE,
            None,
            total,
            label_size,
            (label_size * 4.0 / 3.0).ceil(),
            window,
        );
        let colored = self.ui.settings.use_colored_provider_icons;
        let slots = self.spend_slots(SCOPE, entries, 1);
        let height = self.fx.value(
            fx::key((SCOPE, "height")),
            (entries.len() as f32 * ROW_PITCH - 12.0).max(0.0),
            fx::SETTLE,
        );
        let mut legend = div().relative().flex_1().min_w_0().h(px(height));
        for ((bucket, spend), (_, row)) in entries.iter().zip(slots) {
            let amount = self.spend_amount(SCOPE, Some(bucket), *spend, 14.0, 20.0, window);
            let kind = bucket.kind();
            legend = legend.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(row * ROW_PITCH))
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(crate::ui::gui::mark::provider_mark(
                        crate::providers::registry::icon(kind),
                        16.0,
                        palette.provider_icon(kind, colored),
                        bucket.badge().as_ref(),
                        palette.plate(),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(nowrap(components::body_strong(
                                bucket.label(),
                                palette.text_primary,
                            ))),
                    )
                    .child(amount),
            );
        }
        // The neutral ring fades in as the last share collapses.
        let empty = self
            .fx
            .toggle(fx::key((SCOPE, "empty")), total == 0, fx::SETTLE);
        let mut segments = Vec::new();
        if empty > 0.0 {
            segments.push((
                crate::ui::gui::color::rgb8((0x78, 0x78, 0x78)).opacity(empty),
                -90.0,
                270.0,
            ));
        }
        for (bucket, start, end) in self.spend_spans(SCOPE, entries, total, false) {
            let (start, end) = donut_arc(start, end);
            segments.push((palette.spend_color_for(&bucket), start, end));
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(16.0))
            .child(
                div()
                    .relative()
                    .size(px(124.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_donut(bounds, &segments, window);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(total_label),
            )
            .child(legend)
            .into_any_element()
    }

    /// Each provider's animated `(column, row)` cell, so a new ranking
    /// glides rows into place instead of jumping.
    fn spend_slots(
        &mut self,
        scope: &'static str,
        entries: &[(UsageBucket, u64)],
        columns: usize,
    ) -> Vec<(f32, f32)> {
        entries
            .iter()
            .enumerate()
            .map(|(index, (bucket, _))| {
                (
                    self.fx.value(
                        fx::key((scope, "column", bucket)),
                        (index % columns) as f32,
                        fx::SETTLE,
                    ),
                    self.fx.value(
                        fx::key((scope, "row", bucket)),
                        (index / columns) as f32,
                        fx::SETTLE,
                    ),
                )
            })
            .collect()
    }

    /// Animated [`spend_spans`]: shares grow and shrink in place. Segments
    /// keep the enabled-provider order rather than the ranking, so a new
    /// ranking never slides one slice across another.
    fn spend_spans(
        &mut self,
        scope: &'static str,
        entries: &[(UsageBucket, u64)],
        total: u64,
        even_when_empty: bool,
    ) -> Vec<(UsageBucket, f32, f32)> {
        let order = self.enabled_spend_buckets();
        let mut entries = entries.to_vec();
        entries.sort_by_key(|(bucket, _)| order.iter().position(|item| item == bucket));
        spend_spans(&entries, total, even_when_empty)
            .into_iter()
            .map(|(bucket, start, end)| {
                let start = self
                    .fx
                    .value(fx::key((scope, "start", &bucket)), start, fx::SETTLE);
                let end = self
                    .fx
                    .value(fx::key((scope, "end", &bucket)), end, fx::SETTLE);
                (bucket, start, end.max(start))
            })
            .collect()
    }

    /// A usage cost whose changed digits roll to the new value.
    fn spend_amount(
        &mut self,
        scope: &'static str,
        bucket: Option<&UsageBucket>,
        spend: u64,
        size: f32,
        line: f32,
        window: &Window,
    ) -> gpui::Div {
        let color = self.palette.text_primary;
        self.rolling_label(
            fx::key((scope, "amount", bucket)),
            crate::format::currency::format(spend),
            spend,
            (size, line, gpui::FontWeight::SEMIBOLD, color),
            window,
        )
        .flex_none()
    }

    /// A label whose changed digits roll from its previous text; `value`
    /// orders the two texts so the digits spin up or down.
    pub(super) fn rolling_label(
        &mut self,
        id: u64,
        text: impl Into<SharedString>,
        value: u64,
        (size, line, weight, color): (f32, f32, gpui::FontWeight, Hsla),
        window: &Window,
    ) -> gpui::Div {
        let frame = self.fx.roll(id, text, value, fx::ROLL);
        components::rolling_text(
            &frame,
            window.text_system(),
            self.palette.font_family.clone(),
            size,
            line,
            weight,
            color,
        )
    }

    /// Rounded segments sized by share, separated by 4 DIP gaps. Segments
    /// sit on animated spans so a period change resizes and reorders them.
    pub(super) fn share_bar(
        &mut self,
        scope: &'static str,
        entries: &[(UsageBucket, u64)],
        total: u64,
    ) -> gpui::Div {
        let mut segments = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-2.0))
            .right(px(-2.0));
        for (bucket, start, end) in self.spend_spans(scope, entries, total, true) {
            segments = segments.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(start))
                    .w(relative(end - start))
                    .px(px(2.0))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(4.0))
                            .bg(self.palette.spend_color_for(&bucket)),
                    ),
            );
        }
        div().relative().w_full().h(px(10.0)).child(segments)
    }
}

/// Ordinary cards are the default, so they leave no entry behind.
fn set_card_layout(
    layouts: &mut std::collections::BTreeMap<String, HomeCardLayout>,
    id: &str,
    layout: HomeCardLayout,
) {
    if layout == HomeCardLayout::Cards {
        layouts.remove(id);
    } else {
        layouts.insert(id.to_owned(), layout);
    }
}

/// Did this block start its column (no measured block above it)?
fn old_is_first(widgets: &HashMap<HomeWidgetId, Bounds<Pixels>>, bounds: Bounds<Pixels>) -> bool {
    !widgets.values().any(|other| {
        (f32::from(other.origin.x) - f32::from(bounds.origin.x)).abs() < 1.0
            && other.origin.y < bounds.origin.y
    })
}

/// Each provider's share as `(start, end)` fractions of the whole, in
/// ranking order. With no spend, `even_when_empty` splits it evenly;
/// otherwise every span collapses to zero width.
fn spend_spans(
    entries: &[(UsageBucket, u64)],
    total: u64,
    even_when_empty: bool,
) -> Vec<(UsageBucket, f32, f32)> {
    let weight = |value: u64| {
        if total == 0 && even_when_empty {
            1.0
        } else {
            value as f64
        }
    };
    let sum: f64 = entries.iter().map(|(_, value)| weight(*value)).sum();
    let mut start = 0.0_f64;
    entries
        .iter()
        .map(|(bucket, value)| {
            let end = if sum > 0.0 {
                start + weight(*value) / sum
            } else {
                start
            };
            let span = (bucket.clone(), start as f32, end as f32);
            start = end;
            span
        })
        .collect()
}

/// Donut angles for a `(start, end)` share, in degrees from 12 o'clock
/// clockwise, keeping half of a 2° gap on both ends. A slice thinner than
/// the gap comes back with a negative sweep, which the painter skips.
fn donut_arc(start: f32, end: f32) -> (f32, f32) {
    const GAP_DEGREES: f32 = 2.0;
    let (start, end) = (-90.0 + start * 360.0, -90.0 + end * 360.0);
    if end - start >= 359.0 {
        (-90.0, 270.0)
    } else {
        (start + GAP_DEGREES / 2.0, end - GAP_DEGREES / 2.0)
    }
}

/// Angular spans of the spend donut at rest.
/// `None` marks the neutral ring drawn when there is no spend at all.
#[cfg(test)]
pub(crate) fn donut_segments(
    entries: &[(UsageBucket, u64)],
    total: u64,
) -> Vec<(Option<UsageBucket>, f32, f32)> {
    if total == 0 {
        return vec![(None, -90.0, 270.0)];
    }
    spend_spans(entries, total, false)
        .into_iter()
        .zip(entries)
        .filter(|(_, (_, spend))| *spend > 0)
        .map(|((bucket, start, end), _)| {
            let (start, end) = donut_arc(start, end);
            (Some(bucket), start, end)
        })
        .collect()
}

/// Widest total label that clears the donut's inner edge with some air.
const DONUT_LABEL_WIDTH: f32 = 60.0;

fn paint_donut(bounds: Bounds<Pixels>, segments: &[(Hsla, f32, f32)], window: &mut Window) {
    const OUTER: f32 = 53.0;
    const INNER: f32 = 34.0;
    let center = point(
        f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.0,
        f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.0,
    );
    let at = |radius: f32, degrees: f32| {
        let radians = degrees * PI / 180.0;
        point(
            px(center.x + radius * radians.cos()),
            px(center.y + radius * radians.sin()),
        )
    };
    for (color, start, end) in segments {
        let sweep = end - start;
        if sweep <= 0.0 {
            continue;
        }
        let mut builder = PathBuilder::fill();
        if sweep >= 359.0 {
            // Full ring: two half arcs outside, two inside (even-odd hole).
            builder.move_to(at(OUTER, -90.0));
            builder.arc_to(
                point(px(OUTER), px(OUTER)),
                px(0.0),
                false,
                true,
                at(OUTER, 90.0),
            );
            builder.arc_to(
                point(px(OUTER), px(OUTER)),
                px(0.0),
                false,
                true,
                at(OUTER, 270.0),
            );
            builder.close();
            builder.move_to(at(INNER, -90.0));
            builder.arc_to(
                point(px(INNER), px(INNER)),
                px(0.0),
                false,
                false,
                at(INNER, 90.0),
            );
            builder.arc_to(
                point(px(INNER), px(INNER)),
                px(0.0),
                false,
                false,
                at(INNER, 270.0),
            );
            builder.close();
        } else {
            let large = sweep > 180.0;
            builder.move_to(at(OUTER, *start));
            builder.arc_to(
                point(px(OUTER), px(OUTER)),
                px(0.0),
                large,
                true,
                at(OUTER, *end),
            );
            builder.line_to(at(INNER, *end));
            builder.arc_to(
                point(px(INNER), px(INNER)),
                px(0.0),
                large,
                false,
                at(INNER, *start),
            );
            builder.close();
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, *color);
        }
    }
}

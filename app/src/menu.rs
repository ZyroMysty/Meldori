//! Rechtsklick-Menüs wie bisher (ContextMenu.svelte): Einträge mit Symbol, Kürzel, Häkchen,
//! Trennlinien und eine Ebene Untermenüs (mit kurzer Schonfrist beim schrägen Hinüberfahren).

use crate::app::MeldoriApp;
use crate::theme::{self, BORDER, CREAM, MUTED, TEXT};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use std::time::{Duration, Instant};

pub type Action = Box<dyn FnOnce(&mut MeldoriApp)>;

pub enum Item {
    Act {
        label: String,
        icon: Option<String>,
        shortcut: Option<String>,
        disabled: bool,
        danger: bool,
        checked: bool,
        action: Option<Action>,
    },
    Sub {
        label: String,
        icon: Option<String>,
        items: Vec<Item>,
        disabled: bool,
    },
    Sep,
}

impl Item {
    pub fn act(label: impl Into<String>, f: impl FnOnce(&mut MeldoriApp) + 'static) -> Self {
        Self::Act {
            label: label.into(),
            icon: None,
            shortcut: None,
            disabled: false,
            danger: false,
            checked: false,
            action: Some(Box::new(f)),
        }
    }
    pub fn sub(label: impl Into<String>, items: Vec<Item>) -> Self {
        Self::Sub {
            label: label.into(),
            icon: None,
            items,
            disabled: false,
        }
    }
    pub fn icon(mut self, i: &str) -> Self {
        match &mut self {
            Self::Act { icon, .. } | Self::Sub { icon, .. } => *icon = Some(i.into()),
            Self::Sep => {}
        }
        self
    }
    pub fn key(mut self, k: &str) -> Self {
        if let Self::Act { shortcut, .. } = &mut self {
            *shortcut = Some(k.into());
        }
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        match &mut self {
            Self::Act { disabled, .. } | Self::Sub { disabled, .. } => *disabled = d,
            Self::Sep => {}
        }
        self
    }
    pub fn danger(mut self) -> Self {
        if let Self::Act { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
    pub fn checked(mut self, c: bool) -> Self {
        if let Self::Act { checked, .. } = &mut self {
            *checked = c;
        }
        self
    }
}

/// Leere Gruppen und doppelte Trennlinien entfernen.
pub fn clean(items: Vec<Option<Item>>) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    for it in items.into_iter().flatten() {
        if matches!(it, Item::Sep) && (out.is_empty() || matches!(out.last(), Some(Item::Sep))) {
            continue;
        }
        out.push(it);
    }
    while matches!(out.last(), Some(Item::Sep)) {
        out.pop();
    }
    out
}

pub struct Menu {
    pos: Pos2,
    items: Vec<Item>,
    sub: Option<usize>,
    /// Zeitpunkt, ab dem das offene Untermenü schließt (Zeiger auf anderem Eintrag)
    leave_at: Option<Instant>,
    opened: u64,
    rects: Vec<Rect>,
}

const ITEM_H: f32 = 29.0;
const PAD: f32 = 5.0;
const GRACE: Duration = Duration::from_millis(350);

impl Menu {
    pub fn new(ctx: &egui::Context, pos: Pos2, items: Vec<Item>) -> Option<Self> {
        let items = clean(items.into_iter().map(Some).collect());
        if items.is_empty() {
            return None;
        }
        Some(Self {
            pos,
            items,
            sub: None,
            leave_at: None,
            opened: ctx.cumulative_pass_nr(),
            rects: vec![],
        })
    }

    /// Zeichnen; gibt die gewählte Aktion zurück oder `Err(())`, wenn das Menü zu schließen ist.
    pub fn show(&mut self, ctx: &egui::Context) -> Result<Option<Action>, ()> {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Err(());
        }
        let pressed_outside = ctx.cumulative_pass_nr() > self.opened + 1
            && ctx
                .input(|i| {
                    i.pointer
                        .any_pressed()
                        .then(|| i.pointer.interact_pos())
                        .flatten()
                })
                .is_some_and(|p| !self.rects.iter().any(|r| r.contains(p)));
        if pressed_outside {
            return Err(());
        }
        let screen = ctx.content_rect();
        let mut rects = vec![];
        let (main_rect, hit, sub_anchor) =
            panel(ctx, "ctx-menu", self.pos, &mut self.items, screen, self.sub);
        rects.push(main_rect);
        // Untermenü öffnen/schließen
        match hit {
            Hit::Run(i) => {
                if let Some(Item::Act { action, .. }) = self.items.get_mut(i) {
                    return Ok(action.take());
                }
            }
            Hit::Hover(i) => {
                let is_sub = matches!(
                    self.items.get(i),
                    Some(Item::Sub {
                        disabled: false,
                        ..
                    })
                );
                if is_sub {
                    self.sub = Some(i);
                    self.leave_at = None;
                } else if self.sub.is_some() && self.leave_at.is_none() {
                    self.leave_at = Some(Instant::now() + GRACE);
                }
            }
            Hit::None => {}
        }
        if let Some(t) = self.leave_at {
            if Instant::now() >= t {
                self.sub = None;
                self.leave_at = None;
            } else {
                ctx.request_repaint_after(GRACE);
            }
        }
        let mut chosen = None;
        if let (Some(si), Some(anchor)) = (self.sub, sub_anchor)
            && let Some(Item::Sub { items, .. }) = self.items.get_mut(si)
        {
            let (r, hit, _) = panel(ctx, "ctx-sub", anchor, items, screen, None);
            rects.push(r);
            if matches!(hit, Hit::Hover(_)) {
                self.leave_at = None;
            }
            if let Hit::Run(i) = hit
                && let Some(Item::Act { action, .. }) = items.get_mut(i)
            {
                chosen = action.take();
            }
        }
        self.rects = rects;
        if chosen.is_some() {
            return Ok(chosen);
        }
        Ok(None)
    }
}

enum Hit {
    None,
    Hover(usize),
    Run(usize),
}

fn width_of(ctx: &egui::Context, items: &[Item]) -> f32 {
    let w = |s: &str, size: f32| {
        ctx.fonts_mut(|f| {
            f.layout_no_wrap(s.to_string(), theme::font(size), TEXT)
                .size()
                .x
        })
    };
    let mut max = 0.0f32;
    for it in items {
        let row = match it {
            Item::Act {
                label, shortcut, ..
            } => {
                6.0 + 18.0
                    + 8.0
                    + w(label, 13.0)
                    + shortcut.as_ref().map_or(0.0, |k| 16.0 + w(k, 11.0))
                    + 10.0
            }
            Item::Sub { label, .. } => 6.0 + 18.0 + 8.0 + w(label, 13.0) + 8.0 + 12.0 + 10.0,
            Item::Sep => 0.0,
        };
        max = max.max(row);
    }
    (max + 2.0 * PAD + 2.0).clamp(220.0, 340.0)
}

/// Ein Menüfeld zeichnen. Gibt das Feld, den Treffer und (für Untermenüs) die Ankerposition zurück.
fn panel(
    ctx: &egui::Context,
    id: &str,
    pos: Pos2,
    items: &mut [Item],
    screen: Rect,
    open_sub: Option<usize>,
) -> (Rect, Hit, Option<Pos2>) {
    let w = width_of(ctx, items);
    let h: f32 = items
        .iter()
        .map(|i| if matches!(i, Item::Sep) { 9.0 } else { ITEM_H })
        .sum::<f32>()
        + 2.0 * PAD
        + 2.0;
    // Im Fenster halten
    let x = if pos.x + w > screen.right() - 4.0 {
        (pos.x - w).max(screen.left() + 4.0)
    } else {
        pos.x
    };
    let y = if pos.y + h > screen.bottom() - 4.0 {
        (screen.bottom() - 4.0 - h).max(screen.top() + 4.0)
    } else {
        pos.y
    };
    let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
    let mut hit = Hit::None;
    let mut anchor = None;
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let p = ui.painter().clone();
            p.add(
                egui::Shadow {
                    offset: [0, 10],
                    blur: 30,
                    spread: 0,
                    color: Color32::from_black_alpha(115),
                }
                .as_shape(rect, CornerRadius::same(10)),
            );
            p.rect(
                rect,
                CornerRadius::same(10),
                Color32::from_rgb(0x24, 0x1f, 0x3a),
                Stroke::new(1.0, BORDER),
                StrokeKind::Inside,
            );
            ui.allocate_rect(rect, Sense::hover());
            let mut cy = rect.top() + PAD + 1.0;
            for (i, it) in items.iter().enumerate() {
                if matches!(it, Item::Sep) {
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(rect.left() + PAD + 6.0, cy + 4.0),
                            vec2(w - 2.0 * PAD - 14.0, 1.0),
                        ),
                        CornerRadius::ZERO,
                        BORDER,
                    );
                    cy += 9.0;
                    continue;
                }
                let r = Rect::from_min_size(
                    pos2(rect.left() + PAD + 1.0, cy),
                    vec2(w - 2.0 * PAD - 2.0, ITEM_H),
                );
                cy += ITEM_H;
                let resp = ui.interact(r, ui.scope_id().with((id, i)), Sense::click());
                let (label, icon, shortcut, disabled, danger, checked, is_sub) = match it {
                    Item::Act {
                        label,
                        icon,
                        shortcut,
                        disabled,
                        danger,
                        checked,
                        ..
                    } => (
                        label,
                        icon,
                        shortcut.as_deref(),
                        *disabled,
                        *danger,
                        *checked,
                        false,
                    ),
                    Item::Sub {
                        label,
                        icon,
                        disabled,
                        ..
                    } => (label, icon, None, *disabled, false, false, true),
                    Item::Sep => unreachable!(),
                };
                let active = (resp.hovered() && !disabled) || (is_sub && open_sub == Some(i));
                if active {
                    p.rect_filled(
                        r,
                        CornerRadius::same(6),
                        Color32::from_rgb(0x3a, 0x31, 0x60),
                    );
                }
                if resp.hovered() {
                    hit = Hit::Hover(i);
                }
                if is_sub && open_sub == Some(i) {
                    anchor = Some(pos2(rect.right() - 4.0, r.top() - PAD - 1.0));
                }
                if resp.clicked() && !disabled && !is_sub {
                    hit = Hit::Run(i);
                }
                let alpha = if disabled { 0.4 } else { 1.0 };
                let color = if danger {
                    Color32::from_rgb(0xff, 0x9a, 0xa9)
                } else {
                    TEXT
                };
                let icon_text = if checked {
                    Some("✓".to_string())
                } else {
                    icon.clone()
                };
                if let Some(ic) = icon_text {
                    p.text(
                        pos2(r.left() + 6.0 + 9.0, r.center().y),
                        Align2::CENTER_CENTER,
                        ic,
                        theme::font(13.0),
                        CREAM.gamma_multiply(alpha),
                    );
                }
                let lx = r.left() + 6.0 + 18.0 + 8.0;
                let mut right = r.right() - 10.0;
                if let Some(k) = shortcut {
                    let g = p.text(
                        pos2(right, r.center().y),
                        Align2::RIGHT_CENTER,
                        k,
                        theme::font(11.0),
                        MUTED.gamma_multiply(alpha),
                    );
                    right = g.left() - 16.0;
                }
                if is_sub {
                    let g = p.text(
                        pos2(right, r.center().y),
                        Align2::RIGHT_CENTER,
                        "›",
                        theme::font(13.0),
                        MUTED.gamma_multiply(alpha),
                    );
                    right = g.left() - 8.0;
                }
                let text = crate::widgets::ellipsize(ui, label, &theme::font(13.0), right - lx);
                p.text(
                    pos2(lx, r.center().y),
                    Align2::LEFT_CENTER,
                    text,
                    theme::font(13.0),
                    color.gamma_multiply(alpha),
                );
            }
        });
    (rect, hit, anchor)
}

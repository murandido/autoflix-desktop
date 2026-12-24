//! Moving through the app with the arrow keys.
//!
//! [`KeyNav::on_press`] and [`KeyNav::on_point`] take the place of GPUI's `on_click` and
//! `on_hover`. Besides answering the mouse, they mark where the element was laid out, so an arrow
//! key can pick the nearest one that way, scroll it into view and give it the look it has under
//! the pointer. Enter then does what a click does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClickEvent, ElementId, MouseButton, ParentElement, Pixels, Point, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, canvas, point, prelude::*, px,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }
}

/// The side bar is reached only by going left past the page's edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    Page,
    Rail,
}

type Press = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Hover = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type Menu = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

#[derive(Clone)]
struct Target {
    bounds: Bounds<Pixels>,
    /// The part of the window its scrolling parents let it show in.
    clip: Bounds<Pixels>,
    zone: Zone,
    /// Where a page begins: its main button.
    start: bool,
    /// Elements that belong together, such as the side bar's. Coming to them from elsewhere
    /// leads to the current one.
    group: Option<&'static str>,
    current: bool,
    press: Press,
}

#[derive(Default)]
struct Nav {
    targets: Vec<Target>,
    hovers: Vec<(ElementId, Bounds<Pixels>, Zone, Hover)>,
    menus: Vec<(Bounds<Pixels>, Menu)>,
    scrollers: Vec<ScrollHandle>,
    /// Handles of the lists that have no other owner, by element id.
    owned_scrollers: HashMap<ElementId, ScrollHandle>,
    /// What the mouse is on, and what the keyboard is.
    under_mouse: HashMap<ElementId, Hover>,
    under_key: HashMap<ElementId, Hover>,
    /// Where the keyboard is, in window coordinates, and on which side: the open side bar lies
    /// over the page's edge.
    at: Point<Pixels>,
    zone: Zone,
    mouse: Point<Pixels>,
    /// The keyboard moved last, not the mouse.
    by_key: bool,
    /// It has just taken over, and what the mouse was on still shows it.
    took_over: bool,
    /// Where the page was left for the side bar.
    page_at: Option<Point<Pixels>>,
    page: Option<ScrollHandle>,
    /// A dialog or menu is over the page.
    layered: bool,
    /// A text field that shows has the caret.
    typing: bool,
    /// A menu has ended, and what is laid out after it lies behind it.
    sealed: bool,
    /// The newest move; older ones stop following their target.
    epoch: u64,
}

thread_local! {
    static NAV: RefCell<Nav> = RefCell::new(Nav::default());
}

fn nav<R>(f: impl FnOnce(&mut Nav) -> R) -> R {
    NAV.with(|n| f(&mut n.borrow_mut()))
}

/// Call at the start of each main-window frame, with the page's scroller.
pub fn begin_frame(page: &ScrollHandle) {
    nav(|n| {
        n.targets.clear();
        n.hovers.clear();
        n.menus.clear();
        n.scrollers.clear();
        n.layered = false;
        n.typing = false;
        n.sealed = false;
        n.page = Some(page.clone());
    });
}

/// Elements the mouse can click that are no use to the keyboard: what lies behind a dialog, and
/// the dialog itself.
fn is_surface(id: &ElementId) -> bool {
    let id = id.to_string();
    ["panel", "backdrop", "overlay", "modal-card"].iter().any(|s| id.contains(s))
}

pub trait KeyNav: StatefulInteractiveElement + ParentElement + Sized {
    /// `on_click`, from the keyboard too.
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press_target(Zone::Page, false, None, f)
    }

    /// The same, for the element a page starts on.
    fn on_press_first(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press_target(Zone::Page, true, None, f)
    }

    /// The same, for one of a group. A page with a group starts on its current one.
    fn on_press_in(
        self,
        group: &'static str,
        current: bool,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press_target(Zone::Page, current, Some((group, current)), f)
    }

    /// The same, for the side bar.
    fn on_press_rail(
        self,
        current: bool,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press_target(Zone::Rail, false, Some(("side-bar", current)), f)
    }

    #[doc(hidden)]
    fn press_target(
        mut self,
        zone: Zone,
        start: bool,
        group: Option<(&'static str, bool)>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (group, current) = (group.map(|g| g.0), group.is_some_and(|g| g.1));
        let press: Press = Rc::new(f);
        let clicked = press.clone();
        let surface = self.interactivity().element_id.as_ref().is_some_and(is_surface);
        let this = self.on_click(move |ev, window, cx| clicked(ev, window, cx));
        if surface {
            return this;
        }
        this.child(marker(move |n, bounds, clip| {
            n.targets.push(Target { bounds, clip, zone, start, group, current, press: press.clone() });
        }))
    }

    /// `on_hover`, also told when the keyboard comes and goes.
    fn on_point(self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.point_target(Zone::Page, f)
    }

    /// The same, for the side bar and what is in it.
    fn on_point_rail(self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.point_target(Zone::Rail, f)
    }

    #[doc(hidden)]
    fn point_target(
        mut self,
        zone: Zone,
        f: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        let hover: Hover = Rc::new(f);
        let id = self
            .interactivity()
            .element_id
            .clone()
            .unwrap_or_else(|| ElementId::Name("unnamed".into()));
        let (real, real_id) = (hover.clone(), id.clone());
        self.on_hover(move |on, window, cx| {
            let by_key = nav(|n| {
                if *on {
                    n.under_mouse.insert(real_id.clone(), real.clone());
                } else {
                    n.under_mouse.remove(&real_id);
                }
                n.by_key
            });
            if !by_key {
                real(on, window, cx);
            }
        })
        .child(marker(move |n, bounds, _| n.hovers.push((id.clone(), bounds, zone, hover.clone()))))
    }

    /// Opens a menu at a point: on a right click there, or beside the element from the keyboard.
    fn on_menu(self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        let menu: Menu = Rc::new(f);
        let clicked = menu.clone();
        self.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            clicked(ev.position, window, cx);
        })
        .child(marker(move |n, bounds, _| n.menus.push((bounds, menu.clone()))))
    }

    /// A list that scrolls up and down, and that the arrow keys can scroll.
    fn scroll_list(mut self) -> Self {
        let id = self
            .interactivity()
            .element_id
            .clone()
            .unwrap_or_else(|| ElementId::Name("unnamed".into()));
        let handle = nav(|n| n.owned_scrollers.entry(id).or_default().clone());
        scroller(&handle);
        self.overflow_y_scroll().track_scroll(&handle)
    }
}

impl<E: StatefulInteractiveElement + ParentElement> KeyNav for E {}

/// Tells the arrow keys about something they can scroll. Call while building it.
pub fn scroller(handle: &ScrollHandle) {
    nav(|n| n.scrollers.push(handle.clone()));
}

fn marker(
    mark: impl Fn(&mut Nav, Bounds<Pixels>, Bounds<Pixels>) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let clip = window.content_mask().bounds;
            nav(|n| {
                if !n.sealed {
                    mark(n, bounds, clip);
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// What is laid out after this covers everything before it: the first child of a dialog or menu.
pub fn layer() -> impl IntoElement {
    canvas(
        |_, _, _| {
            nav(|n| {
                n.targets.clear();
                n.hovers.clear();
                n.menus.clear();
                n.layered = true;
                n.sealed = false;
            })
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// The last child of a menu over the film. It closes the menu's [`layer`], and puts an edge on what
/// the keyboard is on: white, as the current choices are amber.
pub fn chosen_ring() -> impl IntoElement {
    canvas(
        |_, _, _| nav(|n| n.sealed = true),
        |_, _, window, _| {
            // A text field has its caret.
            if nav(|n| n.typing) {
                return;
            }
            let Some(t) = nav(|n| n.by_key.then(|| under(&n.targets, n.at, Some(n.zone))).flatten())
            else {
                return;
            };
            window.paint_quad(gpui::quad(
                t.bounds,
                crate::ui::theme::radii::pill(),
                gpui::transparent_black(),
                px(3.),
                crate::ui::theme::colors::white(),
                gpui::BorderStyle::Solid,
            ));
        },
    )
    .absolute()
    .size_0()
}

/// The keyboard opened a menu: it goes on from there, wherever the mouse was.
pub fn enter_menu(window: &mut Window) {
    nav(|n| {
        n.took_over |= !n.by_key;
        n.by_key = true;
    });
    enter_page(window);
}

/// A text field with the caret is being drawn.
pub fn typing() {
    nav(|n| n.typing = true);
}

/// Whether the keyboard, not the mouse, is choosing.
pub fn active() -> bool {
    nav(|n| n.by_key)
}

/// The mouse moved or scrolled: it takes over from the keyboard.
pub fn mouse_used(to: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let (leave, enter) = nav(|n| {
        let d = to - n.mouse;
        let resting = f32::from(d.x).abs() < 2.0 && f32::from(d.y).abs() < 2.0;
        n.mouse = to;
        if !n.by_key || resting {
            return (Vec::new(), Vec::new());
        }
        n.by_key = false;
        n.epoch += 1;
        // What vanished under the mouse never told it was left: only what is there now counts.
        let shown =
            |id: &ElementId| n.hovers.iter().any(|(i, b, ..)| i == id && b.contains(&to));
        let enter: Vec<Hover> =
            n.under_mouse.iter().filter(|(id, _)| shown(id)).map(|(_, f)| f.clone()).collect();
        (n.under_key.drain().map(|(_, f)| f).collect::<Vec<_>>(), enter)
    });
    for f in leave {
        f(&false, window, cx);
    }
    for f in enter {
        f(&true, window, cx);
    }
}

/// Notices the mouse anywhere in the window, over the side bar and dialogs too.
pub fn mouse_watch() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|ev: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    mouse_used(ev.position, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Gives what the keyboard is on the look it has under the pointer, and takes it off the rest.
fn point_at(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let (leave, enter) = nav(|n| {
        let now: HashMap<ElementId, Hover> = n
            .hovers
            .iter()
            .filter(|(_, b, zone, _)| *zone == n.zone && b.contains(&at))
            .map(|(id, _, _, f)| (id.clone(), f.clone()))
            .collect();
        let missing = |a: &HashMap<ElementId, Hover>, b: &HashMap<ElementId, Hover>| {
            a.iter()
                .filter(|(id, _)| !b.contains_key(*id))
                .map(|(_, f)| f.clone())
                .collect::<Vec<_>>()
        };
        let mut leave = missing(&n.under_key, &now);
        if std::mem::take(&mut n.took_over) {
            leave.extend(missing(&n.under_mouse, &now));
        }
        let changes = (leave, missing(&now, &n.under_key));
        n.under_key = now;
        changes
    });
    for f in leave {
        f(&false, window, cx);
    }
    for f in enter {
        f(&true, window, cx);
    }
}

/// Where the keyboard is, to return to with [`restore`].
pub fn position() -> Option<Point<Pixels>> {
    nav(|n| n.by_key.then_some(n.at))
}

pub fn restore(at: Point<Pixels>, window: &mut Window) {
    go(at, Zone::Page, window);
}

/// The page shows again after something covered it whole: its elements have lost the look of being
/// chosen, so the next one chosen gets it anew.
pub fn uncovered() {
    nav(|n| n.under_key.clear());
}

/// Puts the keyboard on a new page's or dialog's first element, once that is laid out.
pub fn enter_page(window: &mut Window) {
    if !active() {
        return;
    }
    let epoch = nav(|n| {
        n.epoch += 1;
        n.page_at = None;
        n.epoch
    });
    wait_for_start(epoch, 90, window);
}

fn wait_for_start(epoch: u64, frames: u32, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        if nav(|n| n.epoch) != epoch {
            return;
        }
        let found = nav(|n| {
            // A page that is still loading has its side bar but nothing of its own yet. Wait for
            // its main button, and settle for the first thing there is after a while.
            n.targets
                .iter()
                .find(|t| t.start)
                .cloned()
                .or_else(|| if frames < 70 || n.layered { first(&n.targets) } else { None })
        });
        match found {
            Some(t) => go(t.bounds.center(), t.zone, window),
            None if frames > 0 => {
                window.refresh();
                wait_for_start(epoch, frames - 1, window);
            }
            None => {}
        }
    });
}

/// The top-left element of the page that shows.
fn first(targets: &[Target]) -> Option<Target> {
    targets
        .iter()
        .filter(|t| t.zone == Zone::Page && t.clip.contains(&t.bounds.center()))
        .min_by(|a, b| {
            let k = |t: &Target| f32::from(t.bounds.top()) * 3.0 + f32::from(t.bounds.left());
            k(a).total_cmp(&k(b))
        })
        .cloned()
}

/// The smallest element at `at`: what is inside a card comes before the card.
fn under(targets: &[Target], at: Point<Pixels>, zone: Option<Zone>) -> Option<Target> {
    targets
        .iter()
        .filter(|t| t.bounds.contains(&at) && zone.is_none_or(|z| t.zone == z))
        .min_by(|a, b| {
            let k = |t: &Target| f32::from(t.bounds.size.width) * f32::from(t.bounds.size.height);
            k(a).total_cmp(&k(b))
        })
        .cloned()
}

fn nearest(targets: &[Target], at: Point<Pixels>, zone: Zone) -> Option<Target> {
    targets
        .iter()
        .filter(|t| t.zone == zone)
        .min_by(|a, b| {
            let k = |t: &Target| {
                let d = t.bounds.center() - at;
                f32::from(d.x).powi(2) + f32::from(d.y).powi(2)
            };
            k(a).total_cmp(&k(b))
        })
        .cloned()
}

fn gap(a0: Pixels, a1: Pixels, b0: Pixels, b1: Pixels) -> f32 {
    f32::from((b0 - a1).max(a0 - b1)).max(0.0)
}

fn pick(targets: &[Target], from: &Target, dir: Direction) -> Option<Target> {
    let sideways = matches!(dir, Direction::Left | Direction::Right);
    let (fc, fb) = (from.bounds.center(), from.bounds);
    // How far along `dir`, and how far off to the side, `t` is.
    let place = |t: &Target| {
        let (c, b) = (t.bounds.center(), t.bounds);
        let along = f32::from(match dir {
            Direction::Left => fc.x - c.x,
            Direction::Right => c.x - fc.x,
            Direction::Up => fc.y - c.y,
            Direction::Down => c.y - fc.y,
        });
        let aside = if sideways {
            gap(fb.top(), fb.bottom(), b.top(), b.bottom())
        } else {
            gap(fb.left(), fb.right(), b.left(), b.right())
        };
        let drift = f32::from(if sideways { c.y - fc.y } else { c.x - fc.x }).abs();
        (along, aside, drift)
    };
    let shows_across = |t: &Target| {
        let c = t.bounds.center().x;
        c >= t.clip.left() && c <= t.clip.right()
    };
    let shows = |t: &Target| t.clip.contains(&t.bounds.center());
    let best = |keep: &dyn Fn(&Target) -> bool, aside_weight: f32, drift_weight: f32| {
        targets
            .iter()
            .filter(|t| keep(t))
            .filter(|t| place(t).0 > 2.0)
            .min_by(|a, b| {
                let k = |t: &Target| {
                    let (along, aside, drift) = place(t);
                    along + aside * aside_weight + drift * drift_weight
                };
                k(a).total_cmp(&k(b))
            })
            .cloned()
    };
    if !sideways {
        return best(&|t| t.zone == from.zone && (shows_across(t) || t.zone == Zone::Rail), 2.0, 0.2);
    }
    let level = |t: &Target| place(t).1 <= 0.0;
    // Along the same row first, including cards still scrolled out of it.
    best(&|t| t.zone == from.zone && t.clip == from.clip && level(t), 0.0, 1.0)
        .or_else(|| best(&|t| t.zone == from.zone && shows(t) && level(t), 0.0, 1.0))
        .or_else(|| match (from.zone, dir) {
            (Zone::Page, Direction::Left) => best(&|t| t.zone == Zone::Rail, 1.0, 1.0),
            (Zone::Rail, Direction::Right) => best(&|t| t.zone == Zone::Page && shows(t), 1.0, 1.0),
            _ => None,
        })
}

/// `next`, or the current one of its group when `from` is not in it.
fn current_of_group(targets: &[Target], from: &Target, next: Target) -> Target {
    if next.group.is_none() || next.group == from.group {
        return next;
    }
    targets.iter().find(|t| t.current && t.group == next.group).cloned().unwrap_or(next)
}

/// Moves one element over. Returns false when there is nothing to move through.
pub fn step(dir: Direction, window: &mut Window) -> bool {
    let next = nav(|n| {
        let from = if n.by_key {
            under(&n.targets, n.at, Some(n.zone)).or_else(|| nearest(&n.targets, n.at, n.zone))
        } else {
            under(&n.targets, n.mouse, None)
        };
        let Some(from) = from else {
            return n.targets.iter().find(|t| t.start).cloned().or_else(|| first(&n.targets));
        };
        let next = pick(&n.targets, &from, dir)?;
        if from.zone == Zone::Page && next.zone == Zone::Rail {
            n.page_at = Some(from.bounds.center());
        } else if from.zone == Zone::Rail
            && next.zone == Zone::Page
            && let Some(back) = n.page_at.take().and_then(|p| under(&n.targets, p, Some(Zone::Page)))
        {
            return Some(back);
        }
        Some(current_of_group(&n.targets, &from, next))
    });
    match next {
        Some(t) => go(t.bounds.center(), t.zone, window),
        // At the edge: stay, and show where that is.
        None if nav(|n| n.by_key && !n.targets.is_empty()) => {}
        None => return nav(|n| !n.targets.is_empty()),
    }
    true
}

fn go(at: Point<Pixels>, zone: Zone, window: &mut Window) {
    let epoch = nav(|n| {
        n.epoch += 1;
        n.took_over |= !n.by_key;
        n.by_key = true;
        n.at = at;
        n.zone = zone;
        n.epoch
    });
    window.refresh();
    follow(epoch, Instant::now(), 0, window);
}

/// How far a span must move to lie within another.
fn into_span(lo: f32, hi: f32, min: f32, max: f32) -> f32 {
    if hi - lo >= max - min || lo < min {
        min - lo
    } else if hi > max {
        max - hi
    } else {
        0.0
    }
}

fn same_span(a0: Pixels, a1: Pixels, b0: Pixels, b1: Pixels) -> bool {
    f32::from(a0 - b0).abs() < 4.0 && f32::from(a1 - b1).abs() < 4.0
}

/// Each frame, scrolls the chosen element further into view and keeps the look on it.
fn follow(epoch: u64, last: Instant, still: u32, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        let now = Instant::now();
        let vh = f32::from(window.viewport_size().height);
        let Some((t, page, scrollers)) = nav(|n| {
            if n.epoch != epoch || !n.by_key {
                return None;
            }
            // Nearest to where the last frame's scrolling should have brought it.
            let t = nearest(&n.targets, n.at, n.zone)?;
            n.at = t.bounds.center();
            Some((t, n.page.clone().filter(|_| !n.layered), n.scrollers.clone()))
        }) else {
            return;
        };
        let (b, clip) = (t.bounds, t.clip);
        let (top, bottom) = (f32::from(b.top()), f32::from(b.bottom()));
        let ease = 1.0 - (-now.duration_since(last).as_secs_f32().min(0.05) / 0.055).exp();
        let part = |d: f32| if d.abs() < 1.5 { d } else { d * ease };
        let mut moved = point(px(0.), px(0.));

        // Up and down: the page, or the list in a dialog.
        let list = scrollers.iter().find(|h| {
            let s = h.bounds();
            h.max_offset().height > px(0.)
                && same_span(s.left(), s.right(), clip.left(), clip.right())
                && same_span(s.top(), s.bottom(), clip.top(), clip.bottom())
        });
        let vertical = match (list, &page) {
            _ if t.zone == Zone::Rail => list.cloned(),
            (Some(list), _) => Some(list.clone()),
            (None, page) => page.clone(),
        };
        if let Some(h) = vertical {
            let scrolled = -f32::from(h.offset().y);
            let want = if list.is_some() {
                into_span(top, bottom, f32::from(clip.top()) + 16.0, f32::from(clip.bottom()) - 16.0)
            } else if bottom + scrolled < vh * 0.97 {
                // What fits in the page's first screen is seen with the page at its top.
                scrolled
            } else {
                into_span(top, bottom, vh * 0.10, vh * 0.94)
            };
            let room = (f32::from(h.max_offset().height) - scrolled).max(0.0);
            let dy = part(want.clamp(-room, scrolled.max(0.0)));
            if dy.abs() >= 0.5 {
                h.set_offset(h.offset() + point(px(0.), px(dy)));
                moved.y = px(dy);
            }
        }
        // Along its row.
        let row = scrollers.iter().find(|h| {
            let s = h.bounds();
            h.max_offset().width > px(0.)
                && same_span(s.left(), s.right(), clip.left(), clip.right())
                && b.center().y > s.top()
                && b.center().y < s.bottom()
        });
        if let Some(h) = row {
            let edge = f32::from(clip.size.width - b.size.width).max(0.0) * 0.04;
            let want = into_span(
                f32::from(b.left()),
                f32::from(b.right()),
                f32::from(clip.left()) + edge,
                f32::from(clip.right()) - edge,
            );
            let scrolled = -f32::from(h.offset().x);
            let room = (f32::from(h.max_offset().width) - scrolled).max(0.0);
            let dx = part(want.clamp(-room, scrolled.max(0.0)));
            if dx.abs() >= 0.5 {
                h.set_offset(h.offset() + point(px(dx), px(0.)));
                moved.x = px(dx);
            }
        }
        point_at(b.center(), window, cx);
        nav(|n| n.at = b.center() + moved);
        // A few quiet frames more: what scrolled in may still be laid out anew.
        let still = if moved == point(px(0.), px(0.)) { still + 1 } else { 0 };
        if still < 4 {
            window.refresh();
            follow(epoch, now, still, window);
        }
    });
}

/// Presses the chosen element. False when the keyboard has not chosen one.
pub fn activate(window: &mut Window, cx: &mut App) -> bool {
    let Some(press) = nav(|n| n.by_key.then(|| under(&n.targets, n.at, Some(n.zone))).flatten()) else {
        return false;
    };
    // Not from inside the key event: what it presses may change the view that is handling it.
    window.defer(cx, move |window, cx| (press.press)(&ClickEvent::default(), window, cx));
    true
}

/// Opens the chosen element's menu, as a right click does.
pub fn open_menu(window: &mut Window, cx: &mut App) -> bool {
    let Some((at, menu)) = nav(|n| {
        let (b, menu) = n.menus.iter().filter(|_| n.by_key).find(|(b, _)| b.contains(&n.at))?;
        Some((b.center(), menu.clone()))
    }) else {
        return false;
    };
    window.defer(cx, move |window, cx| {
        menu(at, window, cx);
        enter_page(window);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{bounds, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        bounds(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn page(b: Bounds<Pixels>, clip: Bounds<Pixels>) -> Target {
        Target { bounds: b, clip, zone: Zone::Page, start: false, group: None, current: false, press: Rc::new(|_, _, _| {}) }
    }

    /// Home: a rail, two buttons, then two rows of cards, the first scrolled along by one card.
    fn home() -> Vec<Target> {
        let view = rect(104., 0., 1816., 1080.);
        let row = |y| rect(300., y, 1620., 450.);
        let mut all = vec![page(rect(1000., 400., 200., 76.), view), page(rect(1212., 400., 200., 76.), view)];
        for i in 0..7 {
            all.push(page(rect(0. + 310. * i as f32, 520., 288., 432.), row(510.)));
            all.push(page(rect(310. + 310. * i as f32, 1000., 288., 432.), row(990.)));
        }
        for i in 0..4 {
            let b = rect(0., 40. + 82. * i as f32, 104., 76.);
            all.push(Target { zone: Zone::Rail, ..page(b, view) });
        }
        all
    }

    fn from(all: &[Target], x: f32, y: f32) -> Target {
        under(all, point(px(x), px(y)), None).unwrap()
    }

    fn left(t: Option<Target>) -> Option<(f32, f32)> {
        t.map(|t| (f32::from(t.bounds.left()), f32::from(t.bounds.top())))
    }

    #[test]
    fn sideways_stays_in_the_row_and_reaches_cards_scrolled_out() {
        let all = home();
        let card = from(&all, 400., 700.);
        assert_eq!(left(pick(&all, &card, Direction::Right)), Some((620., 520.)));
        assert_eq!(left(pick(&all, &card, Direction::Left)), Some((0., 520.)));
        let last = from(&all, 1870., 700.);
        assert_eq!(left(pick(&all, &last, Direction::Right)), None);
    }

    #[test]
    fn past_the_left_edge_is_the_side_bar_and_right_leaves_it() {
        let all = home();
        let button = from(&all, 1010., 420.);
        let rail = pick(&all, &button, Direction::Left).unwrap();
        assert_eq!(rail.zone, Zone::Rail);
        assert_eq!(pick(&all, &rail, Direction::Left).map(|t| t.zone), None);
        assert_eq!(pick(&all, &rail, Direction::Right).map(|t| t.zone), Some(Zone::Page));
        assert_eq!(pick(&all, &rail, Direction::Up).map(|t| t.zone), Some(Zone::Rail));
    }

    #[test]
    fn coming_to_a_group_leads_to_its_current_element() {
        let mut all = home();
        for (i, t) in all.iter_mut().filter(|t| t.zone == Zone::Rail).enumerate() {
            t.group = Some("side-bar");
            t.current = i == 2;
        }
        let card = from(&all, 400., 700.);
        let rail: Vec<Target> = all.iter().filter(|t| t.zone == Zone::Rail).cloned().collect();
        assert!(current_of_group(&all, &card, rail[0].clone()).current);
        assert!(!current_of_group(&all, &rail[1], rail[0].clone()).current);
    }

    #[test]
    fn up_and_down_go_one_row_at_a_time_and_never_into_the_side_bar() {
        let all = home();
        let button = from(&all, 1010., 420.);
        let row1 = pick(&all, &button, Direction::Down).unwrap();
        assert_eq!(f32::from(row1.bounds.top()), 520.);
        let row2 = pick(&all, &row1, Direction::Down).unwrap();
        assert_eq!(f32::from(row2.bounds.top()), 1000.);
        assert_eq!(left(pick(&all, &row2, Direction::Down)), None);
        assert_eq!(pick(&all, &button, Direction::Up).map(|t| t.zone), None);
    }

    #[test]
    fn the_open_side_bar_does_not_take_what_lies_under_it() {
        let view = rect(0., 0., 1920., 1080.);
        let tape = page(rect(160., 200., 270., 68.), view);
        let bar = Target { zone: Zone::Rail, ..page(rect(0., 200., 330., 76.), view) };
        let all = [tape, bar];
        let at = point(px(290.), px(230.));
        assert_eq!(under(&all, at, Some(Zone::Page)).unwrap().zone, Zone::Page);
        assert_eq!(nearest(&all, at, Zone::Page).unwrap().zone, Zone::Page);
        assert_eq!(under(&all, at, Some(Zone::Rail)).unwrap().zone, Zone::Rail);
    }

    #[test]
    fn a_span_moves_only_as_far_as_it_must() {
        assert_eq!(into_span(100., 200., 50., 500.), 0.0);
        assert_eq!(into_span(10., 60., 50., 500.), 40.0);
        assert_eq!(into_span(480., 580., 50., 500.), -80.0);
        // Too tall to fit: its start shows.
        assert_eq!(into_span(300., 900., 50., 500.), -250.0);
    }
}

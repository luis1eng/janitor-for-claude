#![cfg_attr(not(test), windows_subsystem = "windows")]
mod claude;
mod icon;
mod lang;
mod look;
mod mascot;
mod system;

use claude::backup::{self, Backup};
use claude::clean::{self, Group};
use claude::connectors;
use claude::markets::{self, Market};
use claude::removed::{self, Gone, Watched};
use claude::{Failure, Item, Problem, Roots, Several, Switch, Target};
use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, Vec2, vec2};
use icon::Icon;
use lang::{LANGUAGES, t};
use look::{BLUE, Control, RED, Row, SMALL, bold, boxed, button, dim, filled};
use mascot::{Mascot, Mood, Stage};
use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

const TITLE: &str = "Janitor for Claude";
const AUTHOR: &str = "luis1eng";
const AUTHOR_PAGE: &str = "https://github.com/luis1eng";

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    Plugins,
    Skills,
    Connectors,
    Removed,
    Cleanup,
    Backups,
    Settings,
}

enum Job {
    /// The last one: save a backup first.
    Uninstall(Box<Item>, Vec<Target>, bool),
    UninstallMany(Vec<(Item, Vec<Target>)>, bool),
    RemoveMarket(Box<Item>),
    Clean(Vec<Target>),
    Switch(String, Switch),
    Restore(Backup),
    Forget(Backup),
    ForgetOld(Vec<Backup>),
    LookFor(String),
    ChooseZip,
    LookInZip(PathBuf),
    StayedAway(String),
    StopLooking(String),
    Refresh,
}

enum Done {
    /// Name of the item and what is left on disk.
    Uninstalled(String, Vec<PathBuf>),
    Several(Several),
    /// Bytes freed and what could not be deleted.
    Cleaned(u64, Vec<Problem>),
    ForgotOld(u64, Vec<Problem>),
    /// Name, and its marketplace if Claude does not have it any more.
    Restored(String, Option<String>),
    /// Sentence and name.
    Said(&'static str, String),
    LookedFor(Vec<String>),
    Refreshed,
    Nothing,
}

type Outcome = Result<Done, Failure>;

#[derive(Default)]
struct Scan {
    items: Vec<Item>,
    markets: Vec<Market>,
    warnings: Vec<Problem>,
    groups: Vec<Group>,
    usage: [(&'static str, u64); 5],
    backups: Vec<Backup>,
    backup_dir: PathBuf,
    gone: Vec<Gone>,
    /// Everything could be read: otherwise there is no telling what was removed.
    complete: bool,
}

struct Work {
    receiver: Receiver<(Option<Outcome>, Scan)>,
    /// Over, but the mascot is still showing it.
    ready: Option<(Option<Outcome>, Scan)>,
    text: String,
    /// The lists stay on screen.
    quiet: bool,
}

/// What a dialog is asking about: positions in `scan` and the checkboxes of the doubtful folders.
enum Ask {
    Uninstall(usize, Vec<bool>),
    Leftovers(usize, Vec<bool>),
    Many(Vec<usize>, Vec<bool>),
    Market(usize),
    Clean,
    Restore(usize),
    Forget(usize),
    ForgetOld,
}

struct App {
    tab: Tab,
    mascot: Mascot,
    work: Option<Work>,
    crashed: bool,
    scan: Scan,
    /// One per group of `scan`.
    ticked: Vec<bool>,
    only_repeated: bool,
    /// Items ticked to uninstall them together.
    picked: Option<Vec<usize>>,
    ask: Option<Ask>,
    save_backup: bool,
    claude_open: Arc<AtomicBool>,
    watched: Arc<Mutex<Vec<Watched>>>,
    search: String,
    /// Name to look for in `Removed`.
    lost: String,
    result: Option<Outcome>,
    /// Marketplaces that were left without plugins by what was just uninstalled.
    unused: Vec<String>,
    /// `None` follows the system.
    language: Option<&'static str>,
    /// When what is on screen appeared, for its entrance.
    shown: f64,
    empty: bool,
}

fn main() {
    let language = saved_language();
    lang::set(language.unwrap_or_else(system::language));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1080.0, 720.0]).with_min_inner_size([640.0, 540.0]).with_icon(icon),
        ..Default::default()
    };
    let opened = eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            look::style(&cc.egui_ctx);
            look::fonts(&cc.egui_ctx, lang::current() == "ja");
            let mut app = App {
                tab: Tab::Overview,
                mascot: Mascot::new(&cc.egui_ctx),
                work: None,
                crashed: false,
                scan: Scan::default(),
                ticked: vec![],
                only_repeated: false,
                picked: None,
                ask: None,
                save_backup: true,
                claude_open: Arc::default(),
                watched: Arc::default(),
                search: String::new(),
                lost: String::new(),
                result: None,
                unused: vec![],
                language,
                shown: 0.0,
                empty: false,
            };
            app.watch_claude(&cc.egui_ctx);
            app.start(&cc.egui_ctx, None);
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = opened {
        let help = t("The window could not be opened. The app needs OpenGL 2.0 or later; updating the graphics driver usually fixes it.");
        system::show_error(&format!("{help}\n\n{e}"));
    }
}

/// How the mascot acts it out and what is read meanwhile.
fn scene(job: &Job) -> (Mood, String) {
    let with = |text, name: &str| t(text).replace("{}", name);
    match job {
        Job::Uninstall(item, ..) if item.kind == removed::KIND => (Mood::Leftovers, t("Deleting the leftovers…").into()),
        Job::Uninstall(item, ..) if item.kind == "Connector" => (Mood::Unlink, with("Removing {}…", &item.name)),
        Job::Uninstall(item, ..) => (Mood::Uninstall, with("Uninstalling {}…", &item.name)),
        Job::UninstallMany(items, _) => (Mood::Many, with("Uninstalling {} at once…", &items.len().to_string())),
        Job::RemoveMarket(market) => (Mood::Market, with("Removing {}…", &market.name)),
        Job::Clean(_) => (Mood::Clean, t("Cleaning…").into()),
        Job::Switch(_, switch) => (if switch.on { Mood::Off } else { Mood::On }, String::new()),
        Job::Restore(backup) => (Mood::Restore, with("Restoring {}…", &backup.name)),
        Job::Forget(_) => (Mood::Forget, t("Deleting the backup…").into()),
        Job::ForgetOld(_) => (Mood::Expire, t("Deleting the old backups…").into()),
        Job::LookFor(name) => (Mood::Look, with("Looking for leftovers of {}…", name)),
        Job::ChooseZip | Job::LookInZip(_) => (Mood::Zip, t("Reading the .zip…").into()),
        Job::StopLooking(_) => (Mood::Unlist, String::new()),
        Job::StayedAway(_) | Job::Refresh => (Mood::Scan, t("Working in the Claude folders…").into()),
    }
}

impl App {
    /// `None` only looks at what there is.
    fn start(&mut self, ctx: &egui::Context, job: Option<Job>) {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        let (mood, text) = scene(job.as_ref().unwrap_or(&Job::Refresh));
        let quiet = matches!(job, Some(Job::Switch(..) | Job::StopLooking(_)));
        if quiet { self.mascot.quick(mood) } else { self.mascot.start(mood) }
        self.work = Some(Work { receiver, ready: None, text, quiet });
        self.close_notes();
        self.picked = None;
        thread::spawn(move || {
            // Dropped last, also on panic: the window must wake up to notice the closed channel.
            let _wake = Wake(ctx);
            let sender = sender;
            let roots = Roots::detect();
            let outcome = job.map(|job| match &roots {
                Ok(roots) => run(job, roots),
                Err(problem) => Err(Failure { untouched: true, problems: vec![problem.clone()] }),
            });
            let scan = match roots {
                Ok(roots) => {
                    let (items, mut warnings) = claude::scan(&roots);
                    let complete = removed::complete(&warnings);
                    let gone = removed::gone(&roots, &items, &mut warnings);
                    let markets = markets::list(&roots, &mut warnings);
                    let groups = clean::cleanable(&roots, &items);
                    let usage = clean::usage(&roots, &items, &groups);
                    let backups = backup::list(&roots, &mut warnings);
                    Scan { items, markets, warnings, groups, usage, backups, backup_dir: roots.backups, gone, complete }
                }
                Err(problem) => Scan { warnings: vec![problem], ..Default::default() },
            };
            let _ = sender.send((outcome, scan));
        });
    }

    fn close_notes(&mut self) {
        self.result = None;
        self.crashed = false;
        self.unused.clear();
    }

    fn stage(&self) -> Stage {
        match &self.work {
            Some(Work { quiet: false, ready: None, .. }) => Stage::Working,
            Some(Work { quiet: false, ready: Some((Some(Ok(_)), _)), .. }) => Stage::Finished,
            Some(Work { quiet: false, .. }) => Stage::Failed,
            _ if self.empty => Stage::Empty,
            _ => Stage::Quiet,
        }
    }

    fn finish(&mut self, ctx: &egui::Context) {
        let Some(work) = &mut self.work else { return };
        if work.ready.is_none() {
            match work.receiver.try_recv() {
                Ok(result) => work.ready = Some(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.work = None;
                    self.crashed = true;
                    self.scan = Scan::default();
                    self.ticked.clear();
                    return;
                }
            }
        }
        // The mascot finishes what it was doing, unless there is nothing to tell.
        let wait = !work.quiet && !matches!(work.ready, Some((None | Some(Ok(Done::Nothing)), _))) && !self.mascot.resting();
        let Some((outcome, scan)) = work.ready.take_if(|_| !wait) else { return };
        if !work.quiet {
            self.shown = ctx.input(|i| i.time);
        }
        self.work = None;
        let guided = |name: &str| scan.gone.iter().any(|g| g.known.name == name && !g.known.removed.is_empty());
        let uninstalled = match &outcome {
            Some(Ok(Done::Uninstalled(name, _))) => vec![name.as_str()],
            Some(Ok(Done::Several(several))) => several.done.iter().map(|item| item.name.as_str()).collect(),
            _ => vec![],
        };
        if uninstalled.iter().any(|name| guided(name)) {
            self.go(ctx, Tab::Removed);
        }
        if !uninstalled.is_empty() {
            let used = |markets: &[Market], m: &Market| markets.iter().any(|x| x.item.name == m.item.name && x.item.origin == m.item.origin && !x.used_by.is_empty());
            self.unused = scan.markets.iter().filter(|m| used(&self.scan.markets, m) && m.used_by.is_empty()).map(|m| m.item.name.clone()).collect();
        }
        if matches!(outcome, Some(Ok(Done::LookedFor(_)))) {
            self.lost.clear();
        }
        self.result = outcome;
        removed::watch(&mut lock(&self.watched), &scan.gone);
        self.ticked = scan.groups.iter().map(|group| group.safe).collect();
        self.scan = scan;
    }

    fn go(&mut self, ctx: &egui::Context, tab: Tab) {
        self.tab = tab;
        self.search.clear();
        self.only_repeated = false;
        self.picked = None;
        self.shown = ctx.input(|i| i.time);
    }

    fn watch_claude(&self, ctx: &egui::Context) {
        const EVERY: u64 = 2;
        const LOOK_EVERY: u64 = 16;
        let (open, watched, ctx) = (self.claude_open.clone(), self.watched.clone(), ctx.clone());
        thread::spawn(move || {
            let mut turn = 0u64;
            loop {
                let now = system::claude_running();
                let mut repaint = open.swap(now, Relaxed) != now;
                let waiting = {
                    let mut watched = lock(&watched);
                    watched.iter_mut().for_each(|w| w.tick(now, EVERY));
                    watched.iter().any(|w| w.open.is_some())
                };
                if now && waiting {
                    repaint = true;
                    // Outside the lock: reading the disk may take a while.
                    if turn.is_multiple_of(LOOK_EVERY / EVERY) && let Ok(roots) = Roots::detect() {
                        let present = removed::from_account(&roots);
                        lock(&watched).iter_mut().for_each(|w| w.see(&present));
                    }
                }
                if repaint {
                    ctx.request_repaint();
                }
                turn += 1;
                thread::sleep(Duration::from_secs(EVERY));
            }
        });
    }

    fn end_waits(&mut self, ctx: &egui::Context) {
        if self.work.is_some() || self.crashed || self.ask.is_some() || self.picked.is_some() {
            return;
        }
        let finished = lock(&self.watched).iter().find(|w| w.finished()).map(|w| (w.back, w.name.clone()));
        if let Some((back, name)) = finished {
            // If it is back, looking again is enough to show it.
            self.start(ctx, (!back).then_some(Job::StayedAway(name)));
        }
    }

    fn ask(&mut self, ask: Ask) {
        self.ask = Some(ask);
        self.save_backup = true;
        self.close_notes();
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            self.mascot.paint(ui, 3.0, self.empty || self.work.as_ref().is_some_and(|w| !w.quiet));
            // Both lines take the same width; each size and shift comes from measuring the letters.
            let (space, response) = ui.allocate_exact_size(vec2(106.0, 56.0), egui::Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, TITLE));
            for (text, size, left, top) in [("Janitor", 32.643, -0.26, -2.0), ("for Claude", 22.137, -0.58, 27.0)] {
                let font = egui::FontId::new(size, egui::FontFamily::Name("bold".into()));
                ui.painter().text(space.min + vec2(left, top), egui::Align2::LEFT_TOP, text, font, look::of(ui).ink);
            }
        });
        ui.add_space(22.0);
        let number = |n: usize| if n == 0 { String::new() } else { n.to_string() };
        let count = |tab| number(self.scan.items.iter().filter(|item| tab_of(item) == tab).count());
        let ticked = self.ticked_groups().map(Group::size).sum();
        let tabs = [
            (Tab::Overview, String::new()),
            (Tab::Plugins, count(Tab::Plugins)),
            (Tab::Skills, count(Tab::Skills)),
            (Tab::Connectors, count(Tab::Connectors)),
            (Tab::Removed, number(self.scan.gone.len())),
            (Tab::Cleanup, if ticked == 0 { String::new() } else { human(ticked) }),
            (Tab::Backups, number(self.scan.backups.len())),
            (Tab::Settings, String::new()),
        ];
        ui.spacing_mut().item_spacing.y = 4.0;
        let look = look::of(ui);
        for (tab, detail) in tabs {
            let name = t(NAMES[tab as usize]);
            let current = self.tab == tab && self.search.trim().is_empty();
            let ink = if current { look.blue } else { look.ink };
            let name = if current { bold(name, 15.5) } else { RichText::new(name).size(15.5) }.color(ink);
            let fill = if current { look.on_blue } else { Color32::TRANSPARENT };
            let icon = icon_of(tab);
            let detail = if self.free() { detail } else { String::new() };
            // Room for the icon, which is painted on top.
            let content = (egui::Atom::custom(egui::IdSalt::new("icon"), vec2(30.0, 24.0)), name);
            let button = egui::Button::new(content).right_text(dim(ui, detail)).fill(fill).min_size(vec2(ui.available_width(), 42.0));
            let response = ui.scope(|ui| {
                ui.spacing_mut().button_padding.x = 12.0;
                ui.add(button)
            }).inner;
            let place = egui::Rect::from_center_size(response.rect.left_center() + vec2(24.0, 0.0), Vec2::splat(24.0));
            icon.paint(ui, place, ink, Some(&response));
            if response.clicked() && self.free() {
                self.close_notes();
                self.go(ui.ctx(), tab);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                let open = self.claude_open.load(Relaxed);
                ui.painter().circle_filled(dot.center(), 4.0, if open { look.orange } else { look.teal });
                ui.label(dim(ui, t(if open { "Claude is open" } else { "Claude is closed" })));
            });
        });
    }

    /// No task is running, or only one that leaves the lists on screen.
    fn free(&self) -> bool {
        self.work.as_ref().is_none_or(|w| w.quiet)
    }

    fn top(&mut self, ui: &mut egui::Ui) {
        const TALL: f32 = 46.0;
        let look = look::of(ui);
        ui.horizontal(|ui| {
            let room = ui.available_width() - TALL - ui.spacing().item_spacing.x;
            egui::Frame::new().fill(look.card).stroke(Stroke::new(1.0, look.line)).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 0)).show(ui, |ui| {
                ui.set_width(room - 30.0);
                ui.set_height(TALL - 2.0);
                let (space, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::hover());
                icon::SEARCH.paint(ui, space, look.dim, None);
                let hint = t("Search plugins, skills and connectors");
                let field = egui::TextEdit::singleline(&mut self.search).hint_text(hint).frame(egui::Frame::NONE).font(egui::FontId::proportional(16.0)).desired_width(f32::INFINITY);
                let changed = ui.add_enabled(self.work.is_none(), field).changed();
                if changed {
                    self.picked = None;
                    self.close_notes();
                }
            });
            ui.add_enabled_ui(self.work.is_none(), |ui| {
                if look::icon_button(ui, &icon::REFRESH, TALL, true, t("Refresh")).clicked() {
                    self.start(ui.ctx(), Some(Job::Refresh));
                }
            });
        });
    }

    fn working(&mut self, ui: &mut egui::Ui) {
        let zoom = (ui.available_height() / 40.0).clamp(4.0, 9.0);
        ui.add_space((ui.available_height() - 16.0 * zoom - 60.0).max(0.0) / 2.0);
        ui.vertical_centered(|ui| {
            self.mascot.paint(ui, zoom, false);
            ui.add_space(18.0);
            let Some(work) = &self.work else { return };
            let said = match &work.ready {
                Some((Some(Ok(done)), _)) if self.mascot.celebrating() => said(done).lines().next().map(String::from),
                _ => None,
            };
            ui.label(bold(said.unwrap_or_else(|| work.text.clone()), 21.0));
        });
    }

    fn notes(&mut self, ui: &mut egui::Ui) {
        let look = look::of(ui);
        let mut bad = Vec::new();
        let mut good = None;
        if self.crashed {
            bad.push(t("The task stopped unexpectedly. Refresh to see the current state.").to_string());
        }
        match &self.result {
            Some(Ok(done)) => {
                good = Some(said(done)).filter(|text| !text.is_empty());
                match done {
                    Done::Cleaned(_, problems) | Done::ForgotOld(_, problems) if !problems.is_empty() => {
                        let problems: Vec<_> = problems.iter().map(problem_text).collect();
                        bad.push(format!("{}\n{}", t("This could not be deleted. Close Claude and try again:"), problems.join("\n")));
                    }
                    Done::Several(several) => bad.extend(several.failed.iter().map(|(name, failure)| format!("{}\n{}", t("{} could not be uninstalled.").replace("{}", name), failure_text(failure)))),
                    Done::Restored(_, Some(market)) => bad.push(t("The marketplace of this plugin, {}, is not in Claude any more. If the plugin does not load or update, add it again there.").replace("{}", market)),
                    Done::LookedFor(names) => bad.extend(names.iter().filter(|name| self.scan.complete && !self.scan.gone.iter().any(|g| same(&g.known.name, name))).map(|name| t("{} is installed. Uninstall it from its tab: that also looks for its leftovers.").replace("{}", name))),
                    _ => {}
                }
            }
            Some(Err(failure)) => bad.push(failure_text(failure)),
            None => {}
        }
        if !self.unused.is_empty() {
            let text = t("No plugin uses this marketplace any more: {}. You can remove it in Plugins.").replace("{}", &self.unused.join(", "));
            good = Some(format!("{}\n{text}", good.unwrap_or_default()).trim().to_string());
        }
        let bad = bad.join("\n\n");
        let mut close = false;
        for (text, fill) in [(good.unwrap_or_default(), look.on_blue), (bad, look.on_orange)].iter().filter(|(text, _)| !text.is_empty()) {
            boxed(ui, *fill, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close |= look::icon_button(ui, &icon::CLOSE, 28.0, false, t("Close")).clicked();
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add_space(5.0);
                        ui.label(text);
                    });
                });
            });
        }
        if close {
            self.close_notes();
        }
        if !self.scan.warnings.is_empty() {
            boxed(ui, look.on_orange, |ui| self.scan.warnings.iter().for_each(|problem| _ = ui.label(t("Could not read {}").replace("{}", &problem_text(problem)))));
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        let look = look::of(ui);
        let grown = ((ui.input(|i| i.time) - self.shown) / 0.9).clamp(0.0, 1.0) as f32;
        if grown < 1.0 {
            ui.ctx().request_repaint();
        }
        let grown = 1.0 - (1.0 - grown).powi(3);
        let count = |tab| (self.scan.items.iter().filter(|item| tab_of(item) == tab).count() as f32 * grown).round().to_string();
        let cleanable: u64 = self.scan.groups.iter().map(Group::size).sum();
        let tiles = [
            (Tab::Plugins, t("Plugins"), count(Tab::Plugins), look.on_blue, look.blue),
            (Tab::Skills, t("Skills"), count(Tab::Skills), look.on_violet, look.violet),
            (Tab::Connectors, t("Connectors"), count(Tab::Connectors), look.on_teal, look.teal),
            (Tab::Cleanup, t("Can be cleaned"), human((cleanable as f64 * grown as f64) as u64), look.on_orange, look.orange),
        ];
        let mut go = None;
        // Four together or two and two, never one alone.
        let wide = ui.available_width() >= WIDE;
        const GAP: f32 = 16.0;
        for tiles in tiles.chunks(if wide { 4 } else { 2 }) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let n = tiles.len() as f32;
                let size = vec2((ui.available_width() - GAP * (n - 1.0)) / n, 118.0);
                for (tab, name, number, fill, ink) in tiles {
                    let (space, response) = ui.allocate_exact_size(size, egui::Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}: {number}")));
                    let area = space.translate(vec2(0.0, -3.0 * ui.ctx().animate_bool(response.id, response.hovered())));
                    ui.painter().rect_filled(area, 16, *fill);
                    if response.has_focus() {
                        ui.painter().rect_stroke(area, 16, Stroke::new(2.0, *ink), egui::StrokeKind::Inside);
                    }
                    let at = |y| area.center_top() + vec2(0.0, y);
                    icon_of(*tab).paint(ui, egui::Rect::from_center_size(at(28.0), Vec2::splat(24.0)), *ink, Some(&response));
                    ui.painter().text(at(63.0), egui::Align2::CENTER_CENTER, number, egui::FontId::new(29.0, egui::FontFamily::Name("bold".into())), look.ink);
                    // A long word in some languages may not fit.
                    let label = ui.painter().layout(name.to_string(), egui::FontId::new(14.0, egui::FontFamily::Name("medium".into())), look.ink, size.x - 8.0);
                    ui.painter().galley(at(93.0) - label.size() / 2.0, label, look.ink);
                    if response.clicked() {
                        go = Some(*tab);
                    }
                }
            });
            ui.add_space(GAP - ui.spacing().item_spacing.y);
        }
        look::card(ui, |ui| {
            ui.add_space(10.0);
            if chart(ui, &self.scan.usage, grown) && cleanable > 0 {
                look::at_right(ui, |ui| {
                    if ui.add(filled(t("Review and clean"), BLUE)).clicked() {
                        go = Some(Tab::Cleanup);
                    }
                });
            }
        });
        let alerts = self.alerts();
        if !alerts.is_empty() {
            ui.add_space(14.0);
            ui.label(bold(t("To review"), 19.0));
            // In a row while they fit, in pairs if there are more, one under another in a small window.
            let columns = if !wide { 1 } else if alerts.len() > 3 { 2 } else { alerts.len() };
            for alerts in alerts.chunks(columns) {
                ui.columns(alerts.len(), |columns| {
                    for (ui, (tab, name, why)) in columns.iter_mut().zip(alerts) {
                        if alert(ui, *tab, name, why) {
                            go = Some(*tab);
                        }
                    }
                });
            }
        }
        // Only Windows sends them by itself.
        if cfg!(windows) {
            ui.add_space(14.0);
            boxed(ui, look.on_orange, |ui| {
                ui.label(bold(t("Security notice"), 15.0));
                ui.label(t("If a project, plugin or skill from someone else contains a link to another computer, this app may follow it when it opens or refreshes. Windows could then send that computer data that helps to guess your password. Keep only the ones you trust."));
            });
        }
        if let Some(tab) = go {
            self.close_notes();
            self.go(ui.ctx(), tab);
        }
    }

    /// Two of a kind are named; more are counted together.
    fn alerts(&self) -> Vec<(Tab, String, String)> {
        let name = |item: &Item| item.name.clone();
        let of = |wanted: &dyn Fn(&Item) -> bool| self.scan.items.iter().filter(|item| wanted(item)).map(name).collect::<Vec<_>>();
        let mut repeated = of(&|item| item.kind == "Skill" && !item.twins.is_empty());
        repeated.dedup();
        let left = |g: &Gone| g.left.as_ref().map_or(0, |left| left.maybe.len() + left.edits.len());
        let gone: Vec<_> = self.scan.gone.iter().filter(|g| left(g) > 0).collect();
        let old: Vec<_> = self.scan.backups.iter().filter(|b| b.old()).collect();
        let mut alerts = Vec::new();
        let mut add = |tab, title: &str, names: Vec<String>, why: &str| match names.len() {
            0..=2 => alerts.extend(names.into_iter().map(|name| (tab, name, why.to_string()))),
            n => alerts.push((tab, format!("{}: {n}", t(title)), why.to_string())),
        };
        add(Tab::Connectors, "Connectors", of(&|item| item.broken.is_some()), t("It will probably not work."));
        add(Tab::Skills, "Skills", repeated, t("Repeated"));
        let leftovers: usize = gone.iter().map(|g| left(g)).sum();
        add(Tab::Removed, "Removed", gone.iter().map(|g| g.known.name.clone()).collect(), &t("Possible leftovers: {}").replace("{}", &leftovers.to_string()));
        // Each of the two has its own number.
        if let [_, _] | [_] = gone[..] {
            for (alert, g) in alerts.iter_mut().filter(|(tab, ..)| *tab == Tab::Removed).zip(&gone) {
                alert.2 = t("Possible leftovers: {}").replace("{}", &left(g).to_string());
            }
        }
        if !old.is_empty() {
            alerts.push((Tab::Backups, t("Old backups").into(), format!("{}  ·  {}", old.len(), human(old.iter().map(|b| b.size).sum()))));
        }
        alerts
    }

    /// Plugins, skills, connectors, or whatever has the name that was searched.
    fn list(&mut self, ui: &mut egui::Ui) {
        let look = look::of(ui);
        let items = &self.scan.items;
        let search = self.search.trim().to_lowercase();
        let only_repeated = self.only_repeated && search.is_empty();
        let shown = |item: &Item| if search.is_empty() { tab_of(item) == self.tab && !(only_repeated && item.twins.is_empty()) } else { item.name.to_lowercase().contains(&search) };
        let (mut ask, mut switch) = (None, None);
        for (i, item) in items.iter().enumerate().filter(|(_, item)| shown(item)) {
            let connector = tab_of(item) == Tab::Connectors;
            let (tint, ink) = colors(ui, tab_of(item));
            let mut notes = twins(items, item).into_iter().map(|text| (text, look.blue)).collect::<Vec<_>>();
            if item.built_in {
                notes.push((t("Ships with Claude. Deleting it is not recommended.").into(), look.orange));
            }
            if connector {
                notes.push((item.command.clone(), look.dim));
                notes.push(match item.broken {
                    Some(reason) => (format!("{} {}", t("It will probably not work."), t(reason)), look.orange),
                    None if item.command.contains("://") || connectors::on_network(&item.command) => (t("It is on the network: the app does not check it.").into(), look.dim),
                    None => (t("No problems found. The app does not start it to check it.").into(), look.dim),
                });
            }
            let version = if item.version.is_empty() { String::new() } else { format!("v{}", item.version.trim_start_matches('v')) };
            let meta = [version, if connector { String::new() } else { human(item.size) }, if item.kind == "Extension" { t(item.kind).into() } else { String::new() }, origin(item)];
            let mut controls = Vec::new();
            let picking = self.picked.is_some();
            if !picking {
                match &item.switch {
                    Some(state) => controls.push(Control::Switch(state.on, t(if state.on { "Turn off" } else { "Turn on" }).into())),
                    None if item.account => controls.push(Control::Link(t("Manage on the web"), account_page(item))),
                    None => {}
                }
                controls.push(Control::Button(t(if connector { "Remove" } else { "Uninstall" })));
            }
            let last = controls.len().saturating_sub(1);
            let row = Row {
                icon: icon_of(tab_of(item)),
                tint,
                ink: if item.broken.is_some() { look.orange } else { ink },
                name: &item.name,
                name_ink: if item.built_in { look.orange } else { look.ink },
                meta: meta.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  "),
                notes,
                controls,
            };
            let mut ticked = self.picked.as_ref().is_some_and(|picked| picked.contains(&i));
            let before = ticked;
            let mut more = |ui: &mut egui::Ui| {
                details(ui, item);
                if !item.maybe.is_empty() {
                    ui.add_space(8.0);
                    ui.label(t("These look like they belong to it:"));
                    item.maybe.iter().for_each(|target| contents(ui, target));
                }
                review(ui, item);
            };
            let pressed = row.show(ui, (item.kind, &item.name, item.origin, &item.place), picking.then_some(&mut ticked), None, (!connector).then_some(&mut more));
            if ticked != before && let Some(picked) = &mut self.picked {
                if ticked { picked.push(i) } else { picked.retain(|p| *p != i) }
            }
            match pressed {
                Some(n) if n == last => ask = Some(Ask::Uninstall(i, vec![false; item.maybe.len()])),
                Some(_) => switch = Some(i),
                None => {}
            }
        }
        if self.tab == Tab::Plugins && search.is_empty() && !only_repeated && self.picked.is_none() && !self.scan.markets.is_empty() {
            ui.add_space(14.0);
            ui.label(bold(t("Marketplaces"), 19.0));
            for (i, market) in self.scan.markets.iter().enumerate() {
                let item = &market.item;
                let users = if market.used_by.is_empty() { t("no plugin uses it").into() } else { t("used by {}").replace("{}", &market.used_by.join(", ")) };
                let row = Row {
                    icon: &icon::MARKETS,
                    tint: look.on_blue,
                    ink: look.blue,
                    name: &item.name,
                    name_ink: look.ink,
                    meta: [human(item.size), item.origin.into(), item.place.clone(), users].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  "),
                    notes: vec![],
                    controls: if market.used_by.is_empty() { vec![Control::Button(t("Remove"))] } else { vec![] },
                };
                if row.show(ui, ("market", item.origin, &item.name, i), None, None, Some(&mut |ui| details(ui, item))).is_some() {
                    ask = Some(Ask::Market(i));
                }
            }
        }
        if let Some(ask) = ask {
            self.ask(ask);
        } else if let Some(item) = switch.map(|i| &mut self.scan.items[i])
            && let Some(state) = &mut item.switch
        {
            let job = Job::Switch(item.name.clone(), state.clone());
            // At once on screen. The scan that follows says how it really is.
            state.on = !state.on;
            self.start(ui.ctx(), Some(job));
        }
    }

    fn removed(&mut self, ui: &mut egui::Ui) {
        let look = look::of(ui);
        let mut job = None;
        ui.horizontal_wrapped(|ui| {
            let field = egui::TextEdit::singleline(&mut self.lost).hint_text(t("Name of the plugin or skill")).desired_width(260.0).frame(egui::Frame::new().fill(look.card).stroke(Stroke::new(1.0, look.line)).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 11)));
            let field = ui.add(field);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let valid = removed::named(&self.lost).is_some();
            if (ui.add_enabled(valid, filled(t("Look for leftovers"), BLUE)).clicked() || enter) && valid {
                job = Some(Job::LookFor(self.lost.trim().into()));
            }
            if ui.add(button(t("Choose its .zip…"))).clicked() {
                job = Some(Job::ChooseZip);
            }
        });
        ui.label(dim(ui, t("With the .zip you installed it from, more is found: the app reads in its code which folders it uses. You can also drop it here.")));
        ui.add_space(6.0);
        if !self.scan.complete {
            ui.colored_label(look.orange, t("A Claude file could not be read, so the app cannot tell what was removed. See the notice above."));
        }
        let watched = lock(&self.watched);
        let mut ask = None;
        for (i, gone) in self.scan.gone.iter().enumerate() {
            let left = gone.left.as_ref();
            let count = left.map_or(0, |left| left.maybe.len() + left.edits.len());
            let mut notes = Vec::new();
            if !gone.elsewhere.is_empty() {
                let places: Vec<_> = gone.elsewhere.iter().map(|o| t(o)).collect();
                notes.push((t("Also installed in: {}. Uninstall it there separately.").replace("{}", &places.join("; ")), look.orange));
            }
            let state = match (left, count) {
                (None, _) => String::new(),
                (_, 0) => t("No leftovers in the places the app knows.").into(),
                _ => t("Possible leftovers: {}").replace("{}", &count.to_string()),
            };
            let mut controls = vec![Control::Button(t("Remove from the list"))];
            if count > 0 {
                controls.push(Control::Primary(t("Review and delete")));
            }
            let row = Row {
                icon: &icon::REMOVED,
                tint: look.soft,
                ink: look.dim,
                name: &gone.known.name,
                name_ink: look.ink,
                meta: [t(&gone.known.kind), &state].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  "),
                notes,
                controls,
            };
            let open = watched.iter().find(|w| w.name == gone.known.name).and_then(|w| w.open);
            let mut below = |ui: &mut egui::Ui| steps(ui, gone, open, self.claude_open.load(Relaxed));
            let mut more = |ui: &mut egui::Ui| {
                let Some(left) = left else { return };
                left.maybe.iter().for_each(|target| contents(ui, target));
                details(ui, left);
                for file in &left.traces {
                    ui.label(t("{} mentions its name. The app does not change it.").replace("{}", &file.display().to_string()));
                }
                ui.label(dim(ui, t("It looked by name in the Claude folders, in the hidden folders of your user, in .config and in AppData (Linux: .local/share), and in the paths its code names, if the app has seen it. Data saved under another name that its code does not write out cannot be found.")));
            };
            match row.show(ui, ("gone", &gone.known.name), None, (!gone.known.removed.is_empty()).then_some(&mut below), left.is_some().then_some(&mut more)) {
                Some(0) => job = Some(Job::StopLooking(gone.known.name.clone())),
                Some(_) => ask = left.map(|left| Ask::Leftovers(i, vec![false; left.maybe.len()])),
                None => {}
            }
        }
        drop(watched);
        if let Some(ask) = ask {
            self.ask(ask);
        } else if let Some(job) = job {
            if let Job::StopLooking(name) = &job {
                self.scan.gone.retain(|g| g.known.name != *name);
            }
            self.start(ui.ctx(), Some(job));
        }
    }

    fn cleanup(&mut self, ui: &mut egui::Ui) {
        if self.scan.groups.is_empty() {
            return;
        }
        let look = look::of(ui);
        ui.horizontal_wrapped(|ui| {
            let total = self.ticked_groups().map(Group::size).sum();
            if ui.add_enabled(self.ticked.contains(&true), filled(&t("Clean ({})").replace("{}", &human(total)), BLUE)).clicked() {
                self.ask(Ask::Clean);
            }
            ui.label(dim(ui, t("Your login, settings, projects and conversations are never touched.")));
        });
        ui.add_space(6.0);
        for (group, ticked) in self.scan.groups.iter().zip(&mut self.ticked) {
            let row = Row {
                icon: &icon::CLEANUP,
                tint: look.on_orange,
                ink: look.orange,
                name: t(group.title),
                name_ink: look.ink,
                meta: format!("{}  ·  {}", human(group.size()), t(if group.safe { "Recommended" } else { "Optional: check before ticking" })),
                notes: vec![(t(group.note).into(), look.dim)],
                controls: vec![],
            };
            row.show(ui, group.title, Some(ticked), None, Some(&mut |ui| group.targets.iter().for_each(|target| contents(ui, target))));
        }
    }

    fn ticked_groups(&self) -> impl Iterator<Item = &Group> {
        self.scan.groups.iter().zip(&self.ticked).filter(|(_, ticked)| **ticked).map(|(group, _)| group)
    }

    fn backups(&mut self, ui: &mut egui::Ui) {
        if self.scan.backups.is_empty() {
            return;
        }
        let look = look::of(ui);
        let mut ask = None;
        let old: Vec<_> = self.scan.backups.iter().filter(|b| b.old()).collect();
        if old.is_empty() {
            ui.label(dim(ui, t("A backup may hold passwords or keys that the plugin had saved. Delete the ones you do not need.")));
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui.add(button(&t("Delete the old ones ({})").replace("{}", &old.len().to_string()))).clicked() {
                    ask = Some(Ask::ForgetOld);
                }
                ui.label(dim(ui, t("Over 3 months old. They take {} and may hold keys.").replace("{}", &human(old.iter().map(|b| b.size).sum()))));
            });
        }
        ui.add_space(6.0);
        for (i, backup) in self.scan.backups.iter().enumerate() {
            let row = Row {
                icon: &icon::BACKUPS,
                tint: look.on_blue,
                ink: if backup.old() { look.orange } else { look.blue },
                name: &backup.name,
                name_ink: look.ink,
                meta: format!("{}  ·  {}  ·  {}", t(&backup.kind), human(backup.size), ago(backup.saved)),
                notes: vec![],
                controls: vec![Control::Button(t("Delete")), Control::Primary(t("Restore"))],
            };
            match row.show(ui, &backup.file, None, None, None) {
                Some(0) => ask = Some(Ask::Forget(i)),
                Some(_) => ask = Some(Ask::Restore(i)),
                None => {}
            }
        }
        if let Some(ask) = ask {
            self.ask(ask);
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        look::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(36.0);
                ui.label(bold(t("Language"), 15.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.choose_language(ui));
            });
        });
        look::card(ui, |ui| {
            ui.label(bold(t("Backups"), 15.5));
            ui.label(dim(ui, t("The app saves here a copy of what you uninstall: {}").replace("{}", &self.scan.backup_dir.display().to_string())));
        });
        look::card(ui, |ui| {
            ui.label(bold(format!("{TITLE} {}", env!("CARGO_PKG_VERSION")), 15.5));
            look::link(ui, &t("Made by {}").replace("{}", AUTHOR), AUTHOR_PAGE);
            ui.label(dim(ui, t("Unofficial: not made or endorsed by Anthropic.")));
        });
    }

    fn choose_language(&mut self, ui: &mut egui::Ui) {
        let before = self.language;
        let name = LANGUAGES.iter().find(|l| Some(l.code) == before).map_or(t("System language"), |l| l.name);
        egui::ComboBox::from_id_salt("language").selected_text(name).height(400.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.language, None, t("System language"));
            for language in &LANGUAGES {
                ui.selectable_value(&mut self.language, Some(language.code), language.name);
            }
        });
        if self.language != before {
            lang::set(self.language.unwrap_or_else(system::language));
            look::fonts(ui.ctx(), lang::current() == "ja");
            // If it cannot be saved, the next start follows the system again.
            let _ = save_language(self.language);
        }
    }

    fn title(&mut self, ui: &mut egui::Ui) {
        let searching = !self.search.trim().is_empty();
        let choose = !searching && matches!(self.tab, Tab::Plugins | Tab::Skills);
        let here = || self.scan.items.iter().filter(|item| choose && tab_of(item) == self.tab);
        let (several, repeated) = (here().count() > 1, here().filter(|item| !item.twins.is_empty()).count());
        self.only_repeated &= repeated > 0;
        // Next to the title if it fits, and under it in a small window.
        let wide = ui.available_width() >= 560.0;
        let filter = |ui: &mut egui::Ui, only: &mut bool| {
            if repeated > 0 {
                look::tick(ui, only, t("Show only the repeated ones ({})").replace("{}", &repeated.to_string()));
            }
        };
        ui.horizontal(|ui| {
            ui.set_height(42.0);
            ui.label(bold(t(if searching { "Results" } else { NAMES[self.tab as usize] }), 26.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if several && self.picked.is_none() && ui.add(button(t("Select several"))).clicked() {
                    self.picked = Some(vec![]);
                    self.close_notes();
                }
                if wide {
                    filter(ui, &mut self.only_repeated);
                }
            });
        });
        if !wide {
            filter(ui, &mut self.only_repeated);
        }
    }

    fn picking(&mut self, ui: &mut egui::Ui) {
        let Some(picked) = &mut self.picked else { return };
        // In the order of the list.
        picked.sort_unstable();
        let picked = picked.clone();
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            ui.label(bold(t("Selected: {}").replace("{}", &picked.len().to_string()), 15.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if picked.is_empty() { t("Uninstall").into() } else { format!("{} ({})", t("Uninstall"), picked.len()) };
                if ui.add_enabled(!picked.is_empty(), filled(&label, RED)).clicked() {
                    let doubtful = |i: usize| self.scan.items[i].maybe.len();
                    let ask = match picked[..] {
                        [one] => Ask::Uninstall(one, vec![false; doubtful(one)]),
                        _ => Ask::Many(picked.clone(), vec![false; picked.iter().map(|i| doubtful(*i)).sum()]),
                    };
                    self.ask(ask);
                }
                if ui.add(button(t("Cancel"))).clicked() {
                    self.picked = None;
                }
            });
        });
    }

    fn confirm(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.ask.take() else { return };
        let claude_open = self.claude_open.load(Relaxed);
        let (scan, save) = (&self.scan, &mut self.save_backup);
        let look_out = |ui: &mut egui::Ui, text: String| _ = ui.colored_label(look::of(ui).orange, text);
        let size = ctx.content_rect().size();
        let frame = egui::Frame::new().fill(ctx.global_style().visuals.window_fill).corner_radius(18).inner_margin(24);
        let modal = egui::Modal::new(egui::Id::unique("ask")).frame(frame).show(ctx, |ui| {
            ui.set_width((size.x - 80.0).min(560.0));
            ui.spacing_mut().item_spacing.y = 10.0;
            let title = |ui: &mut egui::Ui, text: &str, name: &str| _ = ui.heading(t(text).replace("{}", name));
            let paths = |ui: &mut egui::Ui, content: &mut dyn FnMut(&mut egui::Ui)| {
                egui::ScrollArea::vertical().max_height((size.y - 460.0).clamp(100.0, 300.0)).show(ui, |ui| boxed(ui, look::of(ui).soft, |ui| content(ui)));
            };
            // Whether the button says that it is forever, and whether it works with Claude open.
            let (action, color, enabled, anytime) = match &mut ask {
                Ask::Uninstall(i, checks) => {
                    let item = &scan.items[*i];
                    let connector = tab_of(item) == Tab::Connectors;
                    title(ui, if connector { "Remove {}?" } else { "Uninstall {}?" }, &item.name);
                    ui.label(t("This is deleted from the PC:"));
                    paths(ui, &mut |ui| details(ui, item));
                    doubtful(ui, &[item], checks);
                    if item.built_in {
                        look_out(ui, t("Ships with Claude. Deleting it is not recommended.").into());
                    }
                    let same_name = |other: &&Item| !std::ptr::eq(*other, item) && other.name == item.name && (tab_of(other) == Tab::Connectors) == connector;
                    let twins: Vec<_> = scan.items.iter().filter(same_name).map(origin).collect();
                    if !twins.is_empty() {
                        look_out(ui, t("Also installed in: {}. Uninstall it there separately.").replace("{}", &twins.join("; ")));
                    }
                    if item.account {
                        look_out(ui, format!("{} {}", t("It comes from your Claude account: unless you remove it there too, it will be downloaded again."), t("After this, the app guides you through the remaining steps.")));
                    }
                    save_first(ui, save, "Save a backup first, to be able to restore it");
                    (t(if !*save { "Delete permanently" } else if connector { "Remove" } else { "Uninstall" }).to_string(), RED, true, false)
                }
                Ask::Leftovers(i, checks) => {
                    let Some(item) = scan.gone[*i].left.as_ref() else { return (false, true) };
                    title(ui, "Delete what is left of {}?", &item.name);
                    if !item.edits.is_empty() {
                        ui.label(t("This is deleted from the PC:"));
                        paths(ui, &mut |ui| details(ui, item));
                    }
                    doubtful(ui, &[item], checks);
                    save_first(ui, save, "Save a backup first, to be able to restore it");
                    (t(if *save { "Delete" } else { "Delete permanently" }).into(), RED, !item.edits.is_empty() || checks.contains(&true), false)
                }
                Ask::Many(picked, checks) => {
                    let items: Vec<_> = picked.iter().map(|i| &scan.items[*i]).collect();
                    title(ui, "Uninstall {} at once?", &items.len().to_string());
                    ui.label(t("This is deleted from the PC:"));
                    paths(ui, &mut |ui| {
                        for item in &items {
                            ui.push_id((item.origin, &item.place, &item.name), |ui| {
                                ui.label(bold(&item.name, 15.0));
                                details(ui, item);
                            });
                            ui.add_space(6.0);
                        }
                    });
                    doubtful(ui, &items, checks);
                    let names = |wanted: &dyn Fn(&Item) -> bool| items.iter().filter(|item| wanted(item)).map(|item| item.name.as_str()).collect::<Vec<_>>().join(", ");
                    for (names, text) in [
                        (names(&|item| item.built_in), "These ship with Claude and deleting them is not recommended: {}"),
                        (names(&|item| item.account), "These come from your Claude account and will be downloaded again unless you remove them there too: {}"),
                    ] {
                        if !names.is_empty() {
                            look_out(ui, t(text).replace("{}", &names));
                        }
                    }
                    save_first(ui, save, "Save a backup of each one first");
                    (format!("{} ({})", t(if *save { "Uninstall" } else { "Delete permanently" }), items.len()), RED, true, false)
                }
                Ask::Market(i) => {
                    let item = &scan.markets[*i].item;
                    title(ui, "Remove the marketplace {}?", &item.name);
                    ui.label(t("No installed plugin uses it. This is deleted from the PC:"));
                    paths(ui, &mut |ui| details(ui, item));
                    look_out(ui, t("There is no backup. To get it back, add it in Claude again: {}").replace("{}", if item.place.is_empty() { &item.name } else { &item.place }));
                    if item.name == markets::OFFICIAL {
                        look_out(ui, t("It is the official one: Claude may add it again by itself.").into());
                    }
                    for file in &item.traces {
                        look_out(ui, t("Claude may add it again, because this project asks for it: {}").replace("{}", &file.display().to_string()));
                    }
                    (t("Remove").into(), RED, true, false)
                }
                Ask::Clean => {
                    let groups: Vec<_> = scan.groups.iter().zip(&self.ticked).filter(|(_, ticked)| **ticked).map(|(group, _)| group).collect();
                    title(ui, "Free {}?", &human(groups.iter().map(|g| g.size()).sum()));
                    ui.label(t("This is deleted permanently, without going to the Recycle Bin:"));
                    paths(ui, &mut |ui| groups.iter().for_each(|group| _ = ui.label(format!("{}  ·  {}", t(group.title), human(group.size())))));
                    (t("Delete permanently").into(), RED, true, false)
                }
                Ask::Restore(i) => {
                    let backup = &scan.backups[*i];
                    title(ui, "Restore {}?", &backup.name);
                    ui.label(t("This is created or gets its entry back. Nothing that already exists is overwritten:"));
                    let mut files = backup.paths.clone();
                    files.dedup();
                    paths(ui, &mut |ui| files.iter().for_each(|path| _ = ui.label(path.display().to_string())));
                    (t("Restore").into(), BLUE, true, false)
                }
                Ask::Forget(i) => {
                    title(ui, "Delete the backup of {}?", &scan.backups[*i].name);
                    ui.label(t("You will not be able to restore it."));
                    (t("Delete permanently").into(), RED, true, true)
                }
                Ask::ForgetOld => {
                    let old: Vec<_> = scan.backups.iter().filter(|b| b.old()).collect();
                    title(ui, "Delete {} old backups?", &old.len().to_string());
                    ui.label(t("You will not be able to restore:"));
                    paths(ui, &mut |ui| old.iter().for_each(|b| _ = ui.label(format!("{}  ·  {}  ·  {}", b.name, human(b.size), ago(b.saved)))));
                    (t("Delete permanently").into(), RED, true, true)
                }
            };
            let blocked = claude_open && !anytime;
            if blocked {
                look_out(ui, t("Claude is open. Close it to clean or uninstall, from the system tray too.").into());
            }
            look::at_right(ui, |ui| {
                let accept = ui.add_enabled(enabled && !blocked, filled(&action, color)).clicked();
                (accept, ui.add(button(t("Cancel"))).clicked())
            })
        });
        let (accept, cancel) = modal.inner;
        if accept {
            self.accept(ctx, ask);
        } else if !cancel && !modal.should_close() {
            self.ask = Some(ask);
        }
    }

    fn accept(&mut self, ctx: &egui::Context, ask: Ask) {
        let save = self.save_backup;
        let chosen = |item: &Item, checks: &[bool]| item.maybe.iter().zip(checks).filter(|(_, ticked)| **ticked).map(|(target, _)| target.clone()).collect::<Vec<_>>();
        let scan = &mut self.scan;
        let job = match ask {
            Ask::Uninstall(i, checks) => {
                let item = scan.items.swap_remove(i);
                let extra = chosen(&item, &checks);
                Some(Job::Uninstall(Box::new(item), extra, save))
            }
            Ask::Leftovers(i, checks) => scan.gone.swap_remove(i).left.map(|item| {
                let extra = chosen(&item, &checks);
                Job::Uninstall(Box::new(item), extra, save)
            }),
            Ask::Many(picked, checks) => {
                let mut checks = &checks[..];
                let mut items = Vec::new();
                for (_, item) in std::mem::take(&mut scan.items).into_iter().enumerate().filter(|(i, _)| picked.contains(i)) {
                    let (own, others) = checks.split_at(item.maybe.len());
                    checks = others;
                    let extra = chosen(&item, own);
                    items.push((item, extra));
                }
                Some(Job::UninstallMany(items, save))
            }
            Ask::Market(i) => Some(Job::RemoveMarket(Box::new(scan.markets.swap_remove(i).item))),
            Ask::Clean => Some(Job::Clean(self.ticked_groups().flat_map(|group| group.targets.clone()).collect())),
            Ask::Restore(i) => Some(Job::Restore(scan.backups.swap_remove(i))),
            Ask::Forget(i) => Some(Job::Forget(scan.backups.swap_remove(i))),
            Ask::ForgetOld => Some(Job::ForgetOld(std::mem::take(&mut scan.backups).into_iter().filter(Backup::old).collect())),
        };
        if let Some(job) = job {
            self.start(ctx, Some(job));
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        // It comes in from a little below.
        let entered = ((ui.input(|i| i.time) - self.shown) / 0.25).clamp(0.0, 1.0) as f32;
        if entered < 1.0 {
            ui.ctx().request_repaint();
            ui.set_opacity(entered);
            ui.add_space(8.0 * (1.0 - entered));
        }
        // A short task is over in a moment, but its lists are about to change.
        if self.work.is_some() {
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        self.notes(ui);
        ui.add_space(4.0);
        self.title(ui);
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        let searching = !self.search.trim().is_empty();
        match self.tab {
            _ if searching => self.list(ui),
            Tab::Overview => self.overview(ui),
            Tab::Removed => self.removed(ui),
            Tab::Cleanup => self.cleanup(ui),
            Tab::Backups => self.backups(ui),
            Tab::Settings => self.settings(ui),
            Tab::Plugins | Tab::Skills | Tab::Connectors => self.list(ui),
        }
        if self.empty {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                self.mascot.paint(ui, 8.0, false);
                ui.add_space(10.0);
                ui.label(RichText::new(t(match self.tab {
                    _ if searching => "Nothing found with that name.",
                    Tab::Removed => "Nothing here yet. The app remembers what it sees installed, so it will appear here even if you remove it from Claude.",
                    Tab::Cleanup => "There is nothing to clean.",
                    Tab::Backups => "There are no backups yet.",
                    _ => "Nothing found here.",
                })).size(16.0).color(look::of(ui).dim));
            });
        }
    }

    fn nothing_here(&self) -> bool {
        let search = self.search.trim().to_lowercase();
        match self.tab {
            _ if !search.is_empty() => !self.scan.items.iter().any(|item| item.name.to_lowercase().contains(&search)),
            Tab::Overview | Tab::Settings => false,
            Tab::Removed => self.scan.gone.is_empty() && self.scan.complete,
            Tab::Cleanup => self.scan.groups.is_empty(),
            Tab::Backups => self.scan.backups.is_empty(),
            tab => !self.scan.items.iter().any(|item| tab_of(item) == tab) && (tab != Tab::Plugins || self.scan.markets.is_empty()),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.finish(&ctx);
        self.end_waits(&ctx);
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(file) = dropped.filter(|_| self.tab == Tab::Removed && self.work.is_none() && self.ask.is_none()) {
            self.start(&ctx, Some(Job::LookInZip(file)));
        }
        self.empty = self.free() && self.nothing_here();
        self.mascot.play(&ctx, self.stage());
        let colors = look::of(ui);
        let panel = |fill, x, y| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::left("menu").resizable(false).show_separator_line(false).exact_size(236.0).frame(panel(colors.menu, 16, 20)).show(ui, |ui| self.menu(ui));
        egui::Panel::top("top").show_separator_line(false).frame(panel(colors.page, 28, 20)).show(ui, |ui| self.top(ui));
        if self.picked.is_some() {
            egui::Panel::bottom("picking").show_separator_line(false).frame(panel(colors.on_blue, 28, 12)).show(ui, |ui| self.picking(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(colors.page)).show(ui, |ui| {
            if !self.free() {
                return self.working(ui);
            }
            let id = (self.tab as u8, self.search.is_empty());
            egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 28, right: 28, top: 2, bottom: 28 }).show(ui, |ui| self.content(ui));
            });
        });
        self.confirm(&ctx);
    }
}

/// Width from which four tiles fit in a row.
const WIDE: f32 = 660.0;
/// In the order of `Tab`.
const NAMES: [&str; 8] = ["Overview", "Plugins", "Skills", "Connectors", "Removed", "Cleanup", "Backups", "Settings"];

fn icon_of(tab: Tab) -> &'static Icon {
    match tab {
        Tab::Overview => &icon::OVERVIEW,
        Tab::Plugins => &icon::PLUGINS,
        Tab::Skills => &icon::SKILLS,
        Tab::Connectors => &icon::CONNECTORS,
        Tab::Removed => &icon::REMOVED,
        Tab::Cleanup => &icon::CLEANUP,
        Tab::Backups => &icon::BACKUPS,
        Tab::Settings => &icon::SETTINGS,
    }
}

/// Background and line of its icon.
fn colors(ui: &egui::Ui, tab: Tab) -> (Color32, Color32) {
    let look = look::of(ui);
    match tab {
        Tab::Skills => (look.on_violet, look.violet),
        Tab::Connectors => (look.on_teal, look.teal),
        Tab::Cleanup => (look.on_orange, look.orange),
        Tab::Removed => (look.soft, look.dim),
        _ => (look.on_blue, look.blue),
    }
}

/// One of the things to review of the overview. Returns whether it was pressed.
fn alert(ui: &mut egui::Ui, tab: Tab, name: &str, why: &str) -> bool {
    let look = look::of(ui);
    let (_, ink) = colors(ui, tab);
    let (space, response) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}. {why}")));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(space, 12, look.soft);
    }
    let circle = space.left_center() + vec2(32.0, 0.0);
    ui.painter().circle_stroke(circle, 21.0, Stroke::new(2.5, ink));
    icon_of(tab).paint(ui, egui::Rect::from_center_size(circle, Vec2::splat(22.0)), ink, Some(&response));
    let text = egui::Rect::from_min_max(space.min + vec2(66.0, 0.0), space.max - vec2(6.0, 0.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
    ui.add_space(12.0);
    ui.style_mut().interaction.selectable_labels = false;
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.add(egui::Label::new(bold(name, 15.0)).truncate());
    ui.add(egui::Label::new(dim(&ui, why)).wrap());
    response.clicked()
}

/// The folders that may belong to `items`, with their checkboxes one after another.
fn doubtful(ui: &mut egui::Ui, items: &[&Item], checks: &mut [bool]) {
    if checks.is_empty() {
        return;
    }
    ui.label(t("These look like they belong to it, but may be from another program. Tick the ones you also want to delete:"));
    if checks.len() > 1 && ui.button(t("Tick all ({})").replace("{}", &checks.len().to_string())).clicked() {
        checks.fill(true);
    }
    egui::ScrollArea::vertical().id_salt("doubtful").max_height(110.0).show(ui, |ui| {
        for (target, ticked) in items.iter().flat_map(|item| &item.maybe).zip(checks) {
            look::tick(ui, ticked, format!("{}: {}", t(target.what), target.path.display()));
        }
    });
}

fn save_first(ui: &mut egui::Ui, save: &mut bool, text: &str) {
    look::tick(ui, save, t(text));
    if !*save {
        ui.colored_label(look::of(ui).orange, t("Without a backup it cannot be recovered."));
    }
}

/// What a task did. The first line is the one that is read while the mascot celebrates.
fn said(done: &Done) -> String {
    match done {
        Done::Uninstalled(name, left) => summary(name, left),
        Done::Several(several) => {
            let names: Vec<_> = several.done.iter().map(|item| item.name.as_str()).collect();
            let done = if names.is_empty() { t("Nothing was uninstalled.").into() } else { t("Uninstalled: {}.").replace("{}", &names.join(", ")) };
            with_left(done, &several.left)
        }
        Done::Cleaned(freed, _) => t("Freed {}.").replace("{}", &human(*freed)),
        Done::ForgotOld(freed, _) => t("Old backups deleted. Freed {}.").replace("{}", &human(*freed)),
        Done::Restored(name, _) => t("{} was restored. Restart Claude to see it.").replace("{}", name),
        Done::Said(sentence, name) => t(sentence).replace("{}", name),
        Done::Refreshed => t("Everything is up to date.").into(),
        Done::LookedFor(names) => t("Finished looking for {}.").replace("{}", &names.join(", ")),
        Done::Nothing => String::new(),
    }
}

fn steps(ui: &mut egui::Ui, gone: &Gone, open: Option<u64>, claude_open: bool) {
    let look = look::of(ui);
    let page = if gone.known.kind == "Skill" { SKILLS_PAGE } else { PLUGINS_PAGE };
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(2.0);
    if !gone.back.is_empty() {
        let places: Vec<_> = gone.back.iter().map(|o| t(o)).collect();
        ui.colored_label(look.orange, t("It came back, so it is still in your account. It is in: {}").replace("{}", &places.join("; ")));
        ui.label(t("Close Claude, remove it on the website, reload the page to see that it stays removed, and uninstall it here again."));
        look::link(ui, t("Open the page to remove it from the account"), page);
        ui.label(dim(ui, t("If the website already shows it as removed, Claude's servers are sending it again: this app cannot prevent that.")));
        return;
    }
    let clean = gone.known.clean;
    let watching = open.filter(|_| claude_open && !clean);
    let minutes = |seconds: u64| (seconds / 60).to_string();
    let last = match open {
        _ if clean => t("It did not come back after opening Claude.").into(),
        Some(seconds) if claude_open => {
            t("Claude is open. It has not come back so far: {} min. Keep both open until {total}.").replace("{}", &minutes(seconds)).replace("{total}", &minutes(removed::WAIT))
        }
        None if claude_open => t("Close Claude completely, from the system tray too, and open it again. The app will check whether it comes back.").to_string(),
        _ => t("Open Claude and leave this app open. It will check whether it comes back.").into(),
    };
    let steps = [
        (true, t("Uninstalled from this PC.").to_string()),
        (clean || watching.is_some(), t("With Claude closed, remove it from your account and reload the page to see that it stays removed.").into()),
        (clean, last),
    ];
    for (n, (done, text)) in steps.into_iter().enumerate() {
        ui.horizontal_top(|ui| {
            let (mark, _) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::hover());
            ui.painter().circle_filled(mark.center(), 13.0, if done { look.on_teal } else { look.soft });
            if done {
                icon::DONE.paint(ui, mark.shrink(4.0), look.teal, None);
            } else {
                ui.painter().text(mark.center(), egui::Align2::CENTER_CENTER, n + 1, egui::FontId::proportional(SMALL), look.ink);
            }
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.label(text);
                if n == 1 && !clean {
                    look::link(ui, t("Open the page to remove it from the account"), page);
                }
                if let Some(seconds) = watching.filter(|_| n == 2) {
                    ui.add(egui::ProgressBar::new(seconds as f32 / removed::WAIT as f32).desired_height(6.0).fill(look::SLICES[0]));
                }
            });
        });
    }
}

fn run(job: Job, roots: &Roots) -> Outcome {
    let failed = |file: &std::path::Path, e: std::io::Error| Failure { untouched: true, problems: vec![(file.display().to_string(), e.to_string())] };
    match job {
        Job::Uninstall(item, _, _) if item.kind == removed::KIND && removed::is_back(roots, &item.name) => {
            Err(Failure { untouched: true, problems: vec![(item.name, "it is installed again".into())] })
        }
        Job::Uninstall(item, extra, save) => {
            let left = if save { backup::uninstall_saving(roots, &item, &extra) } else { claude::uninstall(&item, &extra) };
            left.map(|left| {
                if item.kind == removed::KIND {
                    return Done::Said("The leftovers of {} that you chose were deleted.", item.name);
                }
                remember(roots, &item);
                Done::Uninstalled(item.name, left)
            })
        }
        Job::UninstallMany(items, save) => {
            let several = claude::uninstall_many(roots, items, save);
            several.done.iter().for_each(|item| remember(roots, item));
            Ok(Done::Several(several))
        }
        Job::RemoveMarket(market) => markets::remove(roots, &market).map(|()| Done::Said("The marketplace {} was removed.", market.name)),
        // Deleting half a cache that is in use could leave Claude with errors.
        Job::Clean(_) if system::claude_running() => Err(Failure { untouched: true, problems: vec![("claude".into(), "Claude is open. Close it and try again.".into())] }),
        Job::Clean(targets) => {
            let (freed, problems) = clean::clean(roots, &targets);
            Ok(Done::Cleaned(freed, problems))
        }
        Job::Switch(name, switch) => {
            let said = if switch.on { "{} is off. Restart Claude to apply it." } else { "{} is on. Restart Claude to apply it." };
            switch.flip().map(|()| Done::Said(said, name)).map_err(|e| failed(&switch.file, e))
        }
        Job::Restore(backup) => backup::restore(&backup).map(|()| {
            let _ = removed::restored(roots, &backup.name);
            let market = markets::missing(&backup);
            Done::Restored(backup.name, market)
        }),
        Job::LookFor(name) => look_for(roots, removed::named(&name).into_iter().collect()),
        Job::ChooseZip => match system::choose_zip() {
            Ok(Some(file)) => run(Job::LookInZip(file), roots),
            Ok(None) => Ok(Done::Nothing),
            Err(reason) => Err(Failure { untouched: true, problems: vec![(".zip".into(), reason.into())] }),
        },
        Job::LookInZip(file) => removed::from_zip(roots, &file).map_err(|e| failed(&file, e)).and_then(|known| look_for(roots, known)),
        Job::StayedAway(name) => removed::mark_clean(roots, &name).map(|()| Done::Said("{} did not come back after opening Claude.", name)).map_err(|e| failed(&roots.seen, e)),
        Job::StopLooking(name) => removed::forget(roots, &name).map(|()| Done::Nothing).map_err(|e| failed(&roots.seen, e)),
        Job::Forget(backup) => {
            std::fs::remove_file(&backup.file).map(|()| Done::Said("The backup of {} was deleted.", backup.name)).map_err(|e| failed(&backup.file, e))
        }
        Job::ForgetOld(backups) => {
            let (mut freed, mut problems) = (0, vec![]);
            for backup in backups {
                match std::fs::remove_file(&backup.file) {
                    Ok(()) => freed += backup.size,
                    Err(e) => problems.push((backup.file.display().to_string(), e.to_string())),
                }
            }
            Ok(Done::ForgotOld(freed, problems))
        }
        Job::Refresh => Ok(Done::Refreshed),
    }
}

fn remember(roots: &Roots, item: &Item) {
    if item.kind != "Connector" {
        // The scan that follows reports it if the file cannot be written.
        let _ = removed::uninstalled(roots, item);
    }
}

fn twins(items: &[Item], item: &Item) -> Vec<String> {
    let text = |(index, same): &(usize, Option<bool>)| {
        let other = &items[*index];
        match same {
            Some(true) => t("Repeated, with the same content, in: {}").replace("{}", &origin(other)),
            Some(false) => t("Repeated, with other content, in: {}").replace("{}", &origin(other)),
            None if other.kind == "Skill" => t("One of its skills is also installed separately: {}").replace("{}", &other.name),
            None => t("Also included in the plugin {}").replace("{}", &other.name),
        }
    };
    item.twins.iter().map(text).collect()
}

fn review(ui: &mut egui::Ui, item: &Item) {
    const SHOWN: usize = 20;
    let look = look::of(ui);
    let groups: Vec<_> = item.findings.chunk_by(|a, b| a.0 == b.0).collect();
    let title = if groups.is_empty() { t("Security review: nothing stands out").into() } else { t("Security review: {} things to know").replace("{}", &groups.len().to_string()) };
    ui.add_space(4.0);
    ui.separator();
    ui.horizontal_top(|ui| {
        let (place, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
        icon::SHIELD.paint(ui, place, if groups.is_empty() { look.teal } else { look.orange }, None);
        ui.vertical(|ui| {
            ui.label(bold(title, 15.0));
            for group in groups {
                egui::CollapsingHeader::new(t(group[0].0)).show(ui, |ui| {
                    let shorter = |path: &'_ PathBuf| item.paths.iter().find_map(|t| Some(path.strip_prefix(&t.path).ok()?.display().to_string())).unwrap_or_default();
                    group.iter().take(SHOWN).for_each(|(_, path)| _ = ui.label(dim(ui, shorter(path))));
                    if group.len() > SHOWN {
                        ui.label(dim(ui, t("and {} more").replace("{}", &(group.len() - SHOWN).to_string())));
                    }
                });
            }
            if item.unreviewed > 0 {
                ui.label(t("Files not reviewed, too large or from other libraries: {}").replace("{}", &item.unreviewed.to_string()));
            }
            ui.label(dim(ui, t("It is a guide based on the words in the code, not an antivirus. Many good plugins do these things.")));
        });
    });
}

/// `grown` goes from 0 to 1 when it appears. Returns whether there was something to draw.
fn chart(ui: &mut egui::Ui, usage: &[(&str, u64)], grown: f32) -> bool {
    const SIDE: f32 = 220.0;
    const THICKNESS: f32 = 32.0;
    let look = look::of(ui);
    let total: u64 = usage.iter().map(|(_, size)| size).sum();
    if total == 0 {
        ui.label(dim(ui, t("Nothing found here.")));
        return false;
    }
    let parts: Vec<_> = usage.iter().zip(look::SLICES).filter(|((_, size), _)| *size > 0).map(|((label, size), color)| (t(label), *size, color)).collect();
    let percent = |size: u64| match size as f64 * 100.0 / total as f64 {
        share if share < 1.0 => "< 1 %".to_string(),
        share => format!("{share:.0} %"),
    };
    let growing = |size: u64| human((size as f64 * grown as f64) as u64);
    let ring = |ui: &mut egui::Ui| {
        let (area, response) = ui.allocate_exact_size(Vec2::splat(SIDE), egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, t("Claude uses {} on this PC").replace("{}", &human(total))));
        let (center, radius) = (area.center(), (SIDE - THICKNESS) / 2.0 - 3.0);
        let pointed = response.hover_pos().map(|p| p - center).filter(|v| (v.length() - radius).abs() <= THICKNESS / 2.0 + 3.0);
        let pointed = pointed.map(|v| (v.angle() + TAU / 4.0).rem_euclid(TAU) / TAU);
        // A part that exists is always seen, even if it is tiny. The legend has the real percentages.
        let drawn = |size: u64| (size as f64 / total as f64).max(0.012) as f32;
        let whole: f32 = parts.iter().map(|(_, size, _)| drawn(*size)).sum();
        let gap = if parts.len() > 1 { 2.0 / radius } else { 0.0 };
        let mut start = 0.0;
        let mut hovered = None;
        for (i, (_, size, color)) in parts.iter().enumerate() {
            let share = drawn(*size) / whole * grown;
            if pointed.is_some_and(|p| (start..start + share).contains(&p)) {
                hovered = Some(i);
            }
            let sweep = (share * TAU - gap).max(0.001);
            let steps = (sweep * 40.0).ceil() as usize + 1;
            let point = |step: usize| center + radius * Vec2::angled(start * TAU + gap / 2.0 - TAU / 4.0 + sweep * step as f32 / steps as f32);
            let width = if hovered == Some(i) { THICKNESS + 6.0 } else { THICKNESS };
            ui.painter().add(egui::Shape::line((0..=steps).map(point).collect(), Stroke::new(width, *color)));
            start += share;
        }
        let bold = egui::FontId::new(28.0, egui::FontFamily::Name("bold".into()));
        ui.painter().text(center - vec2(0.0, 9.0), egui::Align2::CENTER_CENTER, growing(total), bold, look.ink);
        ui.painter().text(center + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, t("in total"), egui::FontId::proportional(15.0), look.dim);
        if let Some((label, size, _)) = hovered.map(|i| parts[i]) {
            response.on_hover_text_at_pointer(format!("{label}: {}  ·  {}", human(size), percent(size)));
        }
        hovered
    };
    let legend = |ui: &mut egui::Ui, hovered: Option<usize>| {
        for (i, (label, size, color)) in parts.iter().enumerate() {
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                ui.painter().rect_filled(swatch, 3, *color);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.allocate_ui_with_layout(vec2(46.0, 24.0), Layout::right_to_left(Align::Center), |ui| {
                        ui.set_width(46.0);
                        ui.label(dim(ui, percent(*size)))
                    });
                    ui.label(bold(growing(*size), 15.0));
                    let label = if hovered == Some(i) { bold(*label, 15.0) } else { RichText::new(*label) };
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(label).truncate()));
                });
            });
        }
    };
    if ui.available_width() >= SIDE + 330.0 {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let hovered = ring(ui);
            ui.add_space(26.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.add_space(((SIDE - 32.0 * parts.len() as f32) / 2.0).max(0.0));
                legend(ui, hovered);
            });
        });
    } else {
        let hovered = ui.vertical_centered(ring).inner;
        ui.add_space(12.0);
        legend(ui, hovered);
    }
    true
}

fn details(ui: &mut egui::Ui, item: &Item) {
    if !item.skills.is_empty() {
        ui.label(t("Includes the skills: {}").replace("{}", &item.skills.join(", ")));
    }
    for target in &item.paths {
        contents(ui, target);
    }
    let mut files: Vec<_> = item.edits.iter().map(|e| &e.file).collect();
    files.dedup();
    for file in files {
        ui.label(t("Only its entry in {}").replace("{}", &file.display().to_string()));
    }
    if !item.mentioned.is_empty() {
        ui.add_space(8.0);
        ui.label(t("Its code also names these paths. They may belong to other programs, so the app does not delete them:"));
        for path in &item.mentioned {
            ui.label(dim(ui, path.display().to_string()));
        }
    }
}

fn contents(ui: &mut egui::Ui, target: &Target) {
    const SHOWN: usize = 100;
    ui.label(target.path.display().to_string());
    let title = format!("{}: {} {}, {}", t(target.what), target.files.len(), t("files"), human(target.size));
    egui::CollapsingHeader::new(dim(ui, title)).id_salt(&target.path).show(ui, |ui| {
        for file in target.files.iter().take(SHOWN) {
            ui.label(dim(ui, file.strip_prefix(&target.path).unwrap_or(file).display().to_string()));
        }
        if target.files.len() > SHOWN {
            ui.label(t("and {} more").replace("{}", &(target.files.len() - SHOWN).to_string()));
        }
    });
}

/// A panic in the other thread leaves nothing half written here.
fn lock(watched: &Mutex<Vec<Watched>>) -> MutexGuard<'_, Vec<Watched>> {
    watched.lock().unwrap_or_else(PoisonError::into_inner)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

fn look_for(roots: &Roots, known: Vec<removed::Known>) -> Outcome {
    let names = known.iter().map(|k| k.name.clone()).collect();
    removed::look_for(roots, known).map(|()| Done::LookedFor(names)).map_err(|e| Failure { untouched: true, problems: vec![(roots.seen.display().to_string(), e.to_string())] })
}

const SKILLS_PAGE: &str = "https://claude.ai/customize/skills/yours";
const PLUGINS_PAGE: &str = "https://claude.ai/customize/plugins";

fn account_page(item: &Item) -> &'static str {
    if item.kind == "Skill" { SKILLS_PAGE } else { PLUGINS_PAGE }
}

fn ago(time: SystemTime) -> String {
    let minutes = time.elapsed().unwrap_or_default().as_secs() / 60;
    match minutes {
        0..60 => t("{} min ago").replace("{}", &minutes.to_string()),
        60..1440 => t("{} h ago").replace("{}", &(minutes / 60).to_string()),
        _ => t("{} days ago").replace("{}", &(minutes / 1440).to_string()),
    }
}

fn tab_of(item: &Item) -> Tab {
    match item.kind {
        "Skill" => Tab::Skills,
        "Connector" => Tab::Connectors,
        _ => Tab::Plugins,
    }
}

fn language_file() -> Option<PathBuf> {
    Some(Roots::detect().ok()?.seen.with_file_name("language"))
}

fn saved_language() -> Option<&'static str> {
    let saved = std::fs::read_to_string(language_file()?).ok()?;
    LANGUAGES.iter().map(|l| l.code).find(|code| *code == saved.trim())
}

fn save_language(code: Option<&str>) -> std::io::Result<()> {
    let Some(file) = language_file() else { return Ok(()) };
    let Some(code) = code else { return std::fs::remove_file(file) };
    std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
    std::fs::write(file, code)
}

fn origin(item: &Item) -> String {
    if item.place.is_empty() { t(item.origin).into() } else { format!("{}: {}", t(item.origin), item.place) }
}

fn problem_text((place, reason): &Problem) -> String {
    format!("{place}: {}", t(reason))
}

fn failure_text(failure: &Failure) -> String {
    let title = if failure.untouched { t("Nothing was changed.") } else { t("It could not be finished. Close Claude and try again.") };
    let problems: Vec<_> = failure.problems.iter().map(problem_text).collect();
    format!("{title}\n{}", problems.join("\n"))
}

fn summary(name: &str, left: &[PathBuf]) -> String {
    with_left(t("{} was uninstalled. Checked on disk: its folders and records are gone.").replace("{}", name), left)
}

fn with_left(done: String, left: &[PathBuf]) -> String {
    if left.is_empty() {
        return done;
    }
    let left: Vec<_> = left.iter().map(|p| p.display().to_string()).collect();
    format!("{done}\n{}\n{}", t("These still exist with its name, or mention it:"), left.join("\n"))
}

fn human(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

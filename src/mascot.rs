//! The mascot, which acts out what the app is doing. `assets/mascot.py` draws it and explains how the sheet is laid out.
use eframe::egui::{self, Color32, Rect, pos2, vec2};
use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};

const SIZE: egui::Vec2 = vec2(20.0, 16.0);
/// Milliseconds. A quick task still shows its animation for this long.
const AT_LEAST: u64 = 1800;
/// Milliseconds per frame, at most, to finish what it was doing when a task starts.
const HURRY: u64 = 45;

macro_rules! moods {
    ($($mood:ident $name:literal),*) => {
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub enum Mood { $($mood),* }

        impl Mood {
            const ALL: &[(Mood, &str)] = &[$((Mood::$mood, $name)),*];
        }
    };
}
moods!(
    Idle "idle", Empty "empty", Done "done", Scan "scan", Clean "clean", Uninstall "uninstall", Many "many", Unlink "unlink", Leftovers "leftovers", Market "market",
    Restore "restore", Forget "forget", Expire "expire", Look "look", Zip "zip", On "on", Off "off", Unlist "unlist"
);

struct Animation {
    mood: Mood,
    /// Starts and ends with the broom in its hand.
    broom: bool,
    /// Its first frames: played once, and backwards to leave. The rest repeat.
    start: usize,
    frames: Vec<u64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    row: usize,
    column: usize,
    ms: u64,
}

/// What is left to play. The first frame is on screen.
struct Script {
    away: Vec<u64>,
    animations: Vec<Animation>,
    now: usize,
    frames: VecDeque<Frame>,
}

pub struct Mascot {
    sheet: egui::TextureHandle,
    script: Script,
    until: Instant,
    /// Short action to do as soon as it finishes the one it is doing.
    next: Option<Mood>,
}

impl Mascot {
    pub fn new(ctx: &egui::Context) -> Self {
        let image = eframe::icon_data::from_png_bytes(include_bytes!("../assets/mascot.png")).unwrap_or_default();
        let image = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
        Self { sheet: ctx.load_texture("mascot", image, egui::TextureOptions::NEAREST), script: Script::new(), until: Instant::now(), next: None }
    }

    /// Not left to `show`: a quick task is over before the next frame.
    pub fn start(&mut self, mood: Mood) {
        self.script.start(mood, random());
        self.until = self.until.min(Instant::now() + Duration::from_millis(HURRY));
    }

    /// An action that ends by itself, while the lists stay on screen.
    pub fn quick(&mut self, mood: Mood) {
        if self.resting() { self.start(mood) } else { self.next = Some(mood) }
    }

    fn mood(&self) -> Mood {
        self.script.animations[self.script.now].mood
    }

    pub fn celebrating(&self) -> bool {
        self.mood() == Mood::Done
    }

    /// It is not showing any task.
    pub fn resting(&self) -> bool {
        matches!(self.mood(), Mood::Idle | Mood::Empty)
    }

    /// Once per frame, before painting it.
    pub fn play(&mut self, ctx: &egui::Context, stage: Stage) {
        if self.mood() == Mood::Idle && stage == Stage::Empty {
            self.start(Mood::Empty);
        }
        let now = Instant::now();
        if self.until <= now {
            let frame = self.script.advance(stage, &mut self.next, random());
            // From now and not from `until`: after a pause it goes on where it was.
            self.until = now + Duration::from_millis(frame.ms);
        }
        if !ctx.input(|i| i.viewport().minimized == Some(true)) {
            ctx.request_repaint_after(self.until - now);
        }
    }

    /// `zoom` is points per cell. Still when it is already moving somewhere else.
    pub fn paint(&self, ui: &mut egui::Ui, zoom: f32, still: bool) {
        let Frame { row, column, .. } = if still { Frame { row: 1, column: 0, ms: 0 } } else { self.script.frames[0] };
        // Whole physical pixels per cell and from a whole one: otherwise some come out wider than others.
        let scale = ui.ctx().pixels_per_point();
        let size = SIZE * (zoom * scale).round().max(1.0) / scale;
        let (space, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let corner = (space.min.to_vec2() * scale).round() / scale;
        let sheet = self.sheet.resolution_vec2();
        let cell = Rect::from_min_size(pos2(column as f32 * SIZE.x, row as f32 * SIZE.y), SIZE);
        let uv = Rect::from_min_max((cell.min.to_vec2() / sheet).to_pos2(), (cell.max.to_vec2() / sheet).to_pos2());
        ui.painter().image(self.sheet.id(), Rect::from_min_size(corner.to_pos2(), size), uv, Color32::WHITE);
    }
}

/// What is going on in the window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    Working,
    Finished,
    Failed,
    /// Nothing to do, in a section with nothing in it.
    Empty,
    Quiet,
}

fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

impl Script {
    fn new() -> Self {
        let data: serde_json::Value = serde_json::from_str(include_str!("../assets/mascot.json")).expect("checked by a test");
        let times = |v: &serde_json::Value| v.as_array().into_iter().flatten().filter_map(|ms| ms.as_u64()).collect::<Vec<_>>();
        let animation = |a: &serde_json::Value| Animation {
            mood: Mood::ALL.iter().find(|(_, name)| a["mood"] == **name).map_or(Mood::Idle, |(mood, _)| *mood),
            broom: a["broom"] == true,
            start: a["start"].as_u64().unwrap_or_default() as usize,
            frames: times(&a["ms"]),
        };
        let animations = data["animations"].as_array().into_iter().flatten().map(animation).collect();
        let mut script = Self { away: times(&data["away"]), animations, now: 0, frames: VecDeque::new() };
        script.frames = script.frames(0).collect();
        script
    }

    /// The first row of the sheet is not an animation.
    fn frames(&self, animation: usize) -> impl Iterator<Item = Frame> {
        self.animations[animation].frames.iter().enumerate().map(move |(column, &ms)| Frame { row: animation + 1, column, ms })
    }

    fn pick(&self, mood: Mood, random: u64) -> usize {
        let choices: Vec<_> = (0..self.animations.len()).filter(|&i| self.animations[i].mood == mood && i != self.now).collect();
        // The only one of its kind repeats.
        if choices.is_empty() { self.now } else { choices[(random % choices.len() as u64) as usize] }
    }

    fn change(&mut self, next: usize) {
        let mut frames: Vec<_> = self.frames(self.now).take(self.animations[self.now].start).collect();
        frames.reverse();
        let away = self.away.iter().enumerate().map(|(column, &ms)| Frame { row: 0, column, ms });
        match (self.animations[self.now].broom, self.animations[next].broom) {
            (true, false) => frames.extend(away),
            (false, true) => frames.extend(away.rev()),
            _ => {}
        }
        frames.extend(self.frames(next).take(self.animations[next].start));
        let once: Vec<_> = self.frames(next).skip(self.animations[next].start).collect();
        let times = AT_LEAST.div_ceil(once.iter().map(|f| f.ms).sum());
        frames.extend((0..times).flat_map(|_| once.iter().copied()));
        self.frames.extend(frames);
        self.now = next;
    }

    fn start(&mut self, mood: Mood, random: u64) {
        if self.animations[self.now].mood == mood {
            return;
        }
        // Enough to finish this round, if it goes round more than once.
        let again = (self.now + 1, self.animations[self.now].start);
        if let Some(end) = self.frames.iter().skip(1).position(|f| (f.row, f.column) == again) {
            self.frames.truncate(end + 1);
        }
        self.frames.iter_mut().for_each(|f| f.ms = f.ms.min(HURRY));
        self.change(self.pick(mood, random));
    }

    fn advance(&mut self, stage: Stage, quick: &mut Option<Mood>, random: u64) -> Frame {
        if self.frames.len() == 1 {
            let mood = self.animations[self.now].mood;
            let next = match stage {
                Stage::Working => self.pick(mood, random),
                Stage::Finished if !matches!(mood, Mood::Idle | Mood::Empty | Mood::Done) => self.pick(Mood::Done, random),
                _ => match quick.take() {
                    Some(quick) => self.pick(quick, random),
                    None if stage == Stage::Empty => self.pick(Mood::Empty, random),
                    // The first one is a rest between the others.
                    None if self.now != 0 => 0,
                    None => self.pick(Mood::Idle, random),
                },
            };
            self.change(next);
        }
        self.frames.pop_front();
        self.frames[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_has_every_frame() {
        let script = Script::new();
        let image = eframe::icon_data::from_png_bytes(include_bytes!("../assets/mascot.png")).unwrap();
        assert_eq!(image.height, (script.animations.len() as u32 + 1) * SIZE.y as u32);
        assert_eq!(image.width, script.animations.iter().map(|a| a.frames.len()).max().unwrap() as u32 * SIZE.x as u32);
        assert!(!script.away.is_empty() && script.animations[0].broom);
        assert!(script.animations.iter().all(|a| a.start < a.frames.len() && !a.frames.contains(&0)));
        let data = include_str!("../assets/mascot.json");
        for (mood, name) in Mood::ALL {
            assert!(script.animations.iter().any(|a| a.mood == *mood), "{mood:?}");
            assert!(data.contains(&format!("\"{name}\"")), "{name}");
        }
        for mood in [Mood::Idle, Mood::Scan, Mood::Clean, Mood::Done] {
            assert!(script.animations.iter().filter(|a| a.mood == mood).count() >= 3, "{mood:?}");
        }
    }

    /// Plays at random, with tasks at any moment: no frame may follow another one that the drawings do not join.
    #[test]
    fn nothing_appears_out_of_nowhere() {
        let mut script = Script::new();
        let mut frame = script.frames[0];
        let mut seen = std::collections::HashSet::new();
        let mut quick = None;
        for turn in 0..60_000u64 {
            let random = random();
            if random.is_multiple_of(23) {
                let mood = Mood::ALL[(random >> 32) as usize % Mood::ALL.len()].0;
                if random & 1024 == 0 { script.start(mood, random >> 16) } else { quick = Some(mood) }
            }
            assert!(script.frames.len() < 160, "turn {turn}");
            assert_eq!((script.frames[0].row, script.frames[0].column), (frame.row, frame.column));
            let next = script.advance([Stage::Working, Stage::Finished, Stage::Failed, Stage::Empty, Stage::Quiet][(random >> 11) as usize % 5], &mut quick, random >> 16);
            seen.insert(next.row);
            // Hands and place at either end of a row: (broom, whether it is at that end).
            let end = |f: Frame, last: bool| match f.row {
                0 => (f.column == 0).then_some(true).or((f.column == script.away.len() - 1).then_some(false)),
                row => {
                    let a = &script.animations[row - 1];
                    let at = if last { a.frames.len() - 1 } else { 0 };
                    (f.column == 0 || a.start == 0 && f.column == at).then_some(a.broom)
                }
            };
            if frame.row != next.row {
                assert!(end(frame, true).is_some() && end(frame, true) == end(next, false), "{frame:?} {next:?}");
            } else if next.row == 0 {
                assert!(frame.column.abs_diff(next.column) <= 1);
            } else {
                let a = &script.animations[next.row - 1];
                let round = frame.column == a.frames.len() - 1 && (next.column == a.start || next.column + 1 == a.start);
                // Called while it was starting: it turns back from there.
                let back = frame.column < a.start && (next.column == frame.column || next.column + 1 == frame.column);
                assert!(next.column == frame.column + 1 || round || back, "{frame:?} {next:?}");
            }
            frame = next;
        }
        assert_eq!(seen.len(), script.animations.len() + 1);
    }

    #[test]
    fn follows_the_work() {
        for random in 0..20 {
            for work in Mood::ALL.iter().map(|m| m.0).filter(|m| !matches!(m, Mood::Idle | Mood::Empty | Mood::Done)) {
                for well in [true, false] {
                    let mut script = Script::new();
                    script.start(work, random);
                    assert_eq!(script.animations[script.now].mood, work);
                    let row = script.now + 1;
                    assert!(script.frames.iter().filter(|f| f.row == row).map(|f| f.ms).sum::<u64>() >= AT_LEAST);
                    assert!(script.frames.iter().take_while(|f| f.row != row).map(|f| f.ms).sum::<u64>() < 1000);
                    let now = script.now;
                    while script.now == now {
                        script.advance(if well { Stage::Finished } else { Stage::Failed }, &mut None, random);
                    }
                    assert!(if well { script.animations[script.now].mood == Mood::Done } else { script.now == 0 });
                }
            }
        }
    }
}

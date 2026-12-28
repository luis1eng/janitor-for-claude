//! Line icons, drawn with a small part of what SVG paths allow, in a square of 24 by 24.
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// The points of each line and whether it is closed.
type Lines = Vec<(Vec<Pos2>, bool)>;
/// What the moving part does when the mouse arrives: moment from 0 to 1, displacement, degrees and scale.
type Motion = &'static [(f32, Vec2, f32, f32)];

pub struct Icon {
    still: &'static str,
    moving: &'static str,
    motion: Motion,
}

const REST: (Vec2, f32, f32) = (Vec2::ZERO, 0.0, 1.0);
const SECONDS: f64 = 0.9;
const PUZZLE: Motion = &[(0.4, vec2(2.0, -2.0), 10.0, 1.0), (0.7, vec2(-1.0, 1.0), 0.0, 1.0)];

pub const OVERVIEW: Icon = Icon {
    still: "M5.6 18.4a9 9 0 1 1 12.8 0",
    moving: "M12 12l3.6-3.6M12 12h.01",
    motion: &[(0.0, Vec2::ZERO, -95.0, 1.0), (0.6, Vec2::ZERO, 12.0, 1.0)],
};
pub const PLUGINS: Icon = Icon { still: "", moving: "M4 8h4.2a2.3 2.3 0 1 1 3.6 0H16v4.2a2.3 2.3 0 1 1 0 3.6V20H4z", motion: PUZZLE };
pub const SKILLS: Icon = Icon {
    still: "M13.5 3H6v18h12V7.5zM13.5 3v4.5H18",
    moving: "M12 10.5l1 2.5 2.5 1-2.5 1-1 2.5-1-2.5-2.5-1 2.5-1z",
    motion: &[(0.4, Vec2::ZERO, 90.0, 0.3), (0.7, Vec2::ZERO, 0.0, 1.2)],
};
pub const CONNECTORS: Icon = Icon {
    still: "M6 3h12",
    moving: "M9.5 11V7M14.5 11V7M7 11h10v1a5 5 0 0 1-10 0zM12 17v4",
    motion: &[(0.35, vec2(0.0, 3.0), 0.0, 1.0), (0.6, vec2(0.0, -4.0), 0.0, 1.0)],
};
pub const REMOVED: Icon = Icon {
    still: "",
    moving: "M5 20v-9a7 7 0 0 1 14 0v9l-2.3-2-2.4 2-2.3-2-2.3 2-2.4-2zM9.7 11h.01M14.3 11h.01",
    motion: &[(0.25, vec2(-1.5, -3.0), 0.0, 1.0), (0.75, vec2(1.5, -1.0), 0.0, 1.0)],
};
pub const CLEANUP: Icon = Icon {
    still: "M18 20.5h.01M21 18h.01",
    moving: "M20 3l-7 7.5M9.5 9l5.5 5.5M9.5 9C8 12 5.5 13.5 3 14l7 7c.5-2.5 2-5 5-6.5M6.5 17.5l2-1.5",
    motion: &[(0.2, Vec2::ZERO, -14.0, 1.0), (0.4, Vec2::ZERO, 10.0, 1.0), (0.6, Vec2::ZERO, -14.0, 1.0), (0.8, Vec2::ZERO, 10.0, 1.0)],
};
pub const BACKUPS: Icon = Icon { still: "M4.5 9v11h15V9M10 13h4", moving: "M3 5h18v4H3z", motion: &[(0.5, vec2(0.0, -3.0), -6.0, 1.0)] };
pub const SETTINGS: Icon = Icon {
    still: "M4 8h9M17 8h3M4 16h3M11 16h9",
    moving: "M13 8a2 2 0 1 0 4 0a2 2 0 1 0-4 0M7 16a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
    motion: &[(0.35, vec2(-2.0, 0.0), 0.0, 1.0), (0.7, vec2(2.0, 0.0), 0.0, 1.0)],
};
pub const MARKETS: Icon = Icon { still: "M5 12.5V20h14v-7.5M9.5 20v-4.5h5V20M5 4h14l2 5.5a3 3 0 0 1-6 0 3 3 0 0 1-6 0 3 3 0 0 1-6 0z", moving: "", motion: &[] };
pub const SEARCH: Icon = Icon { still: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M16.2 16.2L20.5 20.5", moving: "", motion: &[] };
pub const REFRESH: Icon = Icon { still: "", moving: "M20 11a8 8 0 0 0-14.3-4L4 9M4 4v5h5M4 13a8 8 0 0 0 14.3 4l1.7-2M20 20v-5h-5", motion: &[(1.0, Vec2::ZERO, 180.0, 1.0)] };
pub const SHIELD: Icon = Icon { still: "M12 3l7.5 3v5.5c0 4.5-3 7.8-7.5 9.5-4.5-1.7-7.5-5-7.5-9.5V6z", moving: "", motion: &[] };
pub const MORE: Icon = Icon { still: "M6 9.5l6 6 6-6", moving: "", motion: &[] };
pub const CLOSE: Icon = Icon { still: "M7 7l10 10M17 7l-10 10", moving: "", motion: &[] };
pub const DONE: Icon = Icon { still: "M5.5 12.5l4.5 4.5 8.5-9", moving: "", motion: &[] };

impl Icon {
    /// `mouse` is the control that has the icon: it moves when the mouse arrives there.
    pub fn paint(&self, ui: &egui::Ui, place: Rect, color: Color32, mouse: Option<&egui::Response>) {
        self.turned(ui, place, color, mouse.map_or(REST, |control| self.moment(ui, control)));
    }

    pub fn turned(&self, ui: &egui::Ui, place: Rect, color: Color32, (shift, degrees, scale): (Vec2, f32, f32)) {
        let zoom = place.width() / 24.0;
        let middle = vec2(12.0, 12.0);
        let turn = egui::emath::Rot2::from_angle(degrees.to_radians());
        draw(ui, self.still, color, zoom, |p| place.min + p.to_vec2() * zoom);
        draw(ui, self.moving, color, zoom, |p| place.min + (turn * ((p.to_vec2() - middle) * scale) + middle + shift) * zoom);
    }

    fn moment(&self, ui: &egui::Ui, control: &egui::Response) -> (Vec2, f32, f32) {
        let now = ui.input(|i| i.time);
        // Whether the mouse was there, and when it arrived.
        let (_, since) = ui.data_mut(|data| {
            let last = data.get_temp_mut_or(control.id.with("icon"), (false, f64::MIN));
            if control.hovered() != last.0 {
                *last = (!last.0, if last.0 { last.1 } else { now });
            }
            *last
        });
        let at = ((now - since) / SECONDS) as f32;
        if at >= 1.0 {
            return REST;
        }
        ui.ctx().request_repaint();
        let (mut before, mut after) = ((0.0, REST), (1.0, REST));
        for (moment, shift, degrees, scale) in self.motion {
            let step = (*moment, (*shift, *degrees, *scale));
            if *moment <= at { before = step } else { after = step; break }
        }
        let share = (at - before.0) / (after.0 - before.0);
        let share = share * share * (3.0 - 2.0 * share);
        let ((shift, degrees, scale), (shift2, degrees2, scale2)) = (before.1, after.1);
        (shift + (shift2 - shift) * share, egui::lerp(degrees..=degrees2, share), egui::lerp(scale..=scale2, share))
    }
}

fn draw(ui: &egui::Ui, path: &'static str, color: Color32, zoom: f32, place: impl Fn(Pos2) -> Pos2) {
    thread_local!(static KNOWN: RefCell<HashMap<&'static str, Lines>> = RefCell::default());
    let stroke = Stroke::new(1.6 * zoom, color);
    KNOWN.with_borrow_mut(|known| {
        for (points, closed) in known.entry(path).or_insert_with(|| lines(path)) {
            let points: Vec<_> = points.iter().map(|p| place(*p)).collect();
            if *closed {
                ui.painter().add(egui::Shape::closed_line(points, stroke));
                continue;
            }
            // The lines of egui end flat.
            for end in [points[0], points[points.len() - 1]] {
                ui.painter().circle_filled(end, stroke.width / 2.0, color);
            }
            ui.painter().add(egui::Shape::line(points, stroke));
        }
    });
}

/// Only what the icons use: M L H V C A Z, also relative.
fn lines(path: &str) -> Lines {
    let mut found: Lines = Vec::new();
    let mut at = Pos2::ZERO;
    for part in path.split_inclusive(|c: char| c.is_ascii_alphabetic()).collect::<Vec<_>>().windows(2) {
        // `split_inclusive` leaves each letter at the end of the previous part.
        let letter = part[0].chars().last().unwrap_or_default();
        let numbers = numbers(part[1].trim_end_matches(|c: char| c.is_ascii_alphabetic()));
        step(letter, &numbers, &mut at, &mut found);
    }
    if path.ends_with('z') {
        step('z', &[], &mut at, &mut found);
    }
    found
}

fn step(letter: char, numbers: &[f32], at: &mut Pos2, found: &mut Lines) {
    if letter == 'z' {
        if let Some(line) = found.last_mut() {
            line.1 = true;
            *at = line.0[0];
        }
        return;
    }
    let size = match letter.to_ascii_uppercase() {
        'H' | 'V' => 1,
        'C' => 6,
        'A' => 7,
        _ => 2,
    };
    for n in numbers.chunks_exact(size) {
        let from = if letter.is_ascii_lowercase() { at.to_vec2() } else { Vec2::ZERO };
        let point = |i: usize| pos2(n[i], n[i + 1]) + from;
        let end = match letter {
            'H' => pos2(n[0], at.y),
            'h' => *at + vec2(n[0], 0.0),
            'V' => pos2(at.x, n[0]),
            'v' => *at + vec2(0.0, n[0]),
            _ => point(size - 2),
        };
        if letter == 'M' {
            found.push((vec![end], false));
        } else if let Some((line, _)) = found.last_mut() {
            match size {
                6 => {
                    let curve = egui::epaint::CubicBezierShape::from_points_stroke([*at, point(0), point(2), end], false, Color32::TRANSPARENT, Stroke::NONE);
                    line.extend((1..=12).map(|i| curve.sample(i as f32 / 12.0)));
                }
                7 => arc(*at, end, n[0], n[3] == 1.0, n[4] == 1.0, line),
                _ => line.push(end),
            }
        }
        *at = end;
    }
}

/// Part of a circle, the long way round or not, clockwise or not.
fn arc(from: Pos2, to: Pos2, radius: f32, long: bool, clockwise: bool, line: &mut Vec<Pos2>) {
    let half = (to - from) / 2.0;
    let radius = radius.max(half.length());
    let far = (radius * radius - half.length_sq()).max(0.0).sqrt();
    let side = if long == clockwise { 1.0 } else { -1.0 };
    let center = from + half + half.normalized().rot90() * far * side;
    let start = (from - center).angle();
    let mut sweep = (to - center).angle() - start;
    if clockwise && sweep < 0.0 {
        sweep += TAU;
    } else if !clockwise && sweep > 0.0 {
        sweep -= TAU;
    }
    let steps = (sweep.abs() / PI * 24.0).ceil().max(1.0);
    line.extend((1..=steps as usize).map(|i| center + radius * Vec2::angled(start + sweep * i as f32 / steps)));
}

/// `-14.3-4` is two numbers.
fn numbers(text: &str) -> Vec<f32> {
    text.replace('-', " -").split_whitespace().filter_map(|n| n.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_stays_in_its_square() {
        for icon in [OVERVIEW, PLUGINS, SKILLS, CONNECTORS, REMOVED, CLEANUP, BACKUPS, SETTINGS, MARKETS, SEARCH, REFRESH, SHIELD, MORE, CLOSE, DONE] {
            let all: Vec<_> = lines(icon.still).into_iter().chain(lines(icon.moving)).collect();
            assert!(!all.is_empty());
            for (points, _) in all {
                assert!(points.len() > 1 && points.iter().all(|p| p.x >= 1.0 && p.x <= 23.0 && p.y >= 1.0 && p.y <= 23.0), "{} {} {points:?}", icon.still, icon.moving);
            }
        }
    }

    #[test]
    fn an_arc_goes_the_right_way() {
        let (points, closed) = &lines("M5 20v-9a7 7 0 0 1 14 0z")[0];
        assert!(*closed && points.iter().any(|p| (p.y - 4.0).abs() < 0.1), "{points:?}");
        assert!((*points.last().unwrap() - pos2(19.0, 11.0)).length() < 0.01);
    }
}

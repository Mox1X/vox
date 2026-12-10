use std::env;

use ratatui::style::{Color, Modifier, Style};

type Rgb = (u8, u8, u8);

const NIGHT: Rgb = (11, 16, 25);
const ICE: Rgb = (236, 247, 255);
const BLUE: Rgb = (140, 216, 255);
const NEAR: Rgb = (153, 174, 199);
const FAR: Rgb = (122, 145, 173);
const RAMP: [u8; 6] = [0, 95, 135, 175, 215, 255];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorMode {
    TrueColor,
    Indexed,
    Plain,
}

impl ColorMode {
    pub fn detect() -> Self {
        if env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) {
            return Self::Plain;
        }
        let term = env::var("TERM").unwrap_or_default();
        let colorterm = env::var("COLORTERM").unwrap_or_default();
        if matches!(colorterm.as_str(), "truecolor" | "24bit")
            || term.ends_with("-direct")
            || term.ends_with("-truecolor")
        {
            Self::TrueColor
        } else if term.contains("256color") {
            Self::Indexed
        } else {
            Self::Plain
        }
    }

    pub fn background(self) -> Style {
        match self.color(NIGHT) {
            Some(color) => Style::default().bg(color),
            None => Style::default(),
        }
    }

    pub fn metadata(self) -> Style {
        self.foreground(FAR)
    }

    pub fn lyric(self, distance: f64, column: f64, focus: f64, active: bool) -> Style {
        let muted = mix(NEAR, FAR, (distance / 6.0).min(1.0));
        let style = self.foreground(mix(muted, mix(ICE, BLUE, column), focus));
        if active {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        }
    }

    fn foreground(self, rgb: Rgb) -> Style {
        match self.color(rgb) {
            Some(color) => Style::default().fg(color),
            None => Style::default(),
        }
    }

    fn color(self, (r, g, b): Rgb) -> Option<Color> {
        match self {
            Self::TrueColor => Some(Color::Rgb(r, g, b)),
            Self::Indexed => Some(Color::Indexed(nearest_index((r, g, b)))),
            Self::Plain => None,
        }
    }
}

fn mix(from: Rgb, to: Rgb, amount: f64) -> Rgb {
    let channel =
        |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount).round() as u8;
    (
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

fn nearest_index((r, g, b): Rgb) -> u8 {
    let slot = |value: u8| {
        let index = RAMP
            .partition_point(|&step| step < value)
            .min(RAMP.len() - 1);
        if index > 0 && RAMP[index] - value >= value - RAMP[index - 1] {
            index - 1
        } else {
            index
        }
    };
    let error = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
    let (ri, gi, bi) = (slot(r), slot(g), slot(b));
    let cube_error = error(r, RAMP[ri]) + error(g, RAMP[gi]) + error(b, RAMP[bi]);
    let mean = (f64::from(r) + f64::from(g) + f64::from(b)) / 3.0;
    let gray_slot = ((mean - 8.0) / 10.0).round().clamp(0.0, 23.0) as u8;
    let gray = gray_slot * 10 + 8;
    if error(r, gray) + error(g, gray) + error(b, gray) < cube_error {
        232 + gray_slot
    } else {
        16 + (ri * 36 + gi * 6 + bi) as u8
    }
}

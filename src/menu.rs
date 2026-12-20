use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_5X8},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
    text::{Baseline, Text},
};
use strum::{EnumCount, EnumIter, EnumProperty, IntoEnumIterator};

const ROWS: usize = 4;
const ROW_HEIGHT: u32 = 8;
const DISPLAY_WIDTH: u32 = 128;
const STRIKE_OFFSET: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, EnumCount, EnumIter, EnumProperty)]
pub enum MenuItem {
    #[strum(props(label = "Home position"))]
    HomePosition,
    #[strum(props(label = "Grip"))]
    Grip,
    #[strum(props(label = "Timings"))]
    Timings,
    #[strum(props(label = "Test", disabled_hint = "set timings"))]
    Test,
    #[strum(props(label = "Operation", disabled_hint = "set timings"))]
    Operation,
    #[strum(props(label = "Sensor"))]
    Sensor,
}

impl MenuItem {
    pub fn from_index(index: usize) -> Self {
        Self::iter()
            .nth(index % Self::COUNT)
            .expect("menu must contain at least one item")
    }

    pub fn index(self) -> usize {
        Self::iter()
            .position(|item| item == self)
            .expect("menu item must be iterable")
    }

    pub fn previous(self) -> Self {
        Self::from_index(self.index() + Self::COUNT - 1)
    }

    pub fn next(self) -> Self {
        Self::from_index(self.index() + 1)
    }

    pub fn label(self) -> &'static str {
        self.get_str("label").expect("menu item must have a label")
    }

    pub fn is_enabled(self, timings_valid: bool) -> bool {
        match self {
            Self::Test | Self::Operation => timings_valid,
            _ => true,
        }
    }

    fn disabled_hint(self) -> Option<&'static str> {
        self.get_str("disabled_hint")
    }

    pub fn draw_view<D>(self, display: &mut D) -> Result<(), D::Error>
    where
        D: DrawTarget<Color = BinaryColor>,
    {
        let draw: fn(&mut D, Self) -> Result<(), D::Error> = match self {
            Self::HomePosition => draw_home_position,
            Self::Grip => draw_grip,
            Self::Operation => draw_operation,
            _ => draw_placeholder,
        };
        draw(display, self)
    }
}

pub fn draw_menu<D>(
    display: &mut D,
    selected: MenuItem,
    timings_valid: bool,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    let first = selected.index().saturating_sub(ROWS - 1);

    for (row, item) in MenuItem::iter().skip(first).take(ROWS).enumerate() {
        draw_menu_line(display, row, item, item == selected, timings_valid)?;
    }

    Ok(())
}

fn draw_menu_line<D>(
    display: &mut D,
    row: usize,
    item: MenuItem,
    highlighted: bool,
    timings_valid: bool,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    draw_line(display, row, item.label(), highlighted)?;
    if item.is_enabled(timings_valid) {
        return Ok(());
    }

    let y = row as i32 * ROW_HEIGHT as i32;
    let foreground = if highlighted {
        BinaryColor::Off
    } else {
        BinaryColor::On
    };
    let char_width = FONT_5X8.character_size.width;

    Rectangle::new(
        Point::new(1, y + STRIKE_OFFSET),
        Size::new(item.label().len() as u32 * char_width, 1),
    )
    .into_styled(PrimitiveStyle::with_fill(foreground))
    .draw(display)?;

    if highlighted && let Some(hint) = item.disabled_hint() {
        let x = (DISPLAY_WIDTH - 1 - hint.len() as u32 * char_width) as i32;
        Text::with_baseline(
            hint,
            Point::new(x, y),
            MonoTextStyle::new(&FONT_5X8, foreground),
            Baseline::Top,
        )
        .draw(display)?;
    }

    Ok(())
}

fn draw_placeholder<D>(display: &mut D, item: MenuItem) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    draw_line(display, 0, item.label(), false)?;
    draw_line(display, 1, "Not implemented", false)?;
    draw_line(display, 3, "Esc/Enter: back", false)?;
    Ok(())
}

fn draw_home_position<D>(display: &mut D, _item: MenuItem) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    draw_line(display, 0, "HOME POSITION", false)?;
    draw_line(display, 1, "Hold Up: raise", false)?;
    draw_line(display, 2, "Hold Down: lower", false)?;
    draw_line(display, 3, "Esc/Enter: menu", false)?;
    Ok(())
}

fn draw_grip<D>(display: &mut D, _item: MenuItem) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    draw_line(display, 0, "GRIP", false)?;
    draw_line(display, 1, "Hold Up: grip", false)?;
    draw_line(display, 2, "Hold Down: release", false)?;
    draw_line(display, 3, "Esc/Enter: menu", false)?;
    Ok(())
}

fn draw_operation<D>(display: &mut D, _item: MenuItem) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    draw_line(display, 0, "OPERATION", false)?;
    draw_line(display, 1, "Watching...", false)?;
    draw_line(display, 2, "Saved timings", false)?;
    draw_line(display, 3, "Esc/Enter: menu", false)?;
    Ok(())
}

pub fn draw_screen<D>(display: &mut D, lines: [&str; ROWS]) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    display.clear(BinaryColor::Off)?;
    for (row, line) in lines.into_iter().enumerate() {
        draw_line(display, row, line, false)?;
    }
    Ok(())
}

pub(crate) fn draw_line<D>(
    display: &mut D,
    row: usize,
    text: &str,
    highlighted: bool,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let y = row as i32 * ROW_HEIGHT as i32;
    let (foreground, background) = if highlighted {
        (BinaryColor::Off, BinaryColor::On)
    } else {
        (BinaryColor::On, BinaryColor::Off)
    };

    Rectangle::new(Point::new(0, y), Size::new(DISPLAY_WIDTH, ROW_HEIGHT))
        .into_styled(PrimitiveStyle::with_fill(background))
        .draw(display)?;

    Text::with_baseline(
        text,
        Point::new(1, y),
        MonoTextStyle::new(&FONT_5X8, foreground),
        Baseline::Top,
    )
    .draw(display)?;

    Ok(())
}

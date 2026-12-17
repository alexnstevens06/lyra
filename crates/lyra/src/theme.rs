use std::borrow::Cow;
use std::sync::LazyLock;

use iced::font::{Family, Stretch, Style, Weight};
use iced::widget::text::{LineHeight, Shaping};
use iced::widget::{button, container, slider, text};
use iced::{Background, Border, Color, Font, Length, Shadow, Theme, Vector};

type Label<'a> = text::Text<'a>;

pub(crate) const BG: Color = Color::from_rgb8(0x14, 0x11, 0x0E);
pub(crate) const RAISED: Color = Color::from_rgb8(0x1E, 0x1A, 0x16);
pub(crate) const HOVER: Color = Color::from_rgb8(0x2A, 0x24, 0x1F);
pub(crate) const LINE: Color = Color::from_rgb8(0x3A, 0x32, 0x2B);
pub(crate) const INK: Color = Color::from_rgb8(0xF4, 0xEF, 0xE6);
pub(crate) const MUTED: Color = Color::from_rgb8(0xA8, 0x9C, 0x8E);
pub(crate) const FAINT: Color = Color::from_rgb8(0x6F, 0x65, 0x5B);
pub(crate) const COPPER: Color = Color::from_rgb8(0xE8, 0xA8, 0x7C);
pub(crate) const INK_DARK: Color = Color::from_rgb8(0x1A, 0x14, 0x10);

pub(crate) const DISPLAY: Font = Font {
    family: Family::Name("Fraunces"),
    weight: Weight::Medium,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

pub(crate) const SANS: Font = Font {
    family: Family::Name("Outfit"),
    weight: Weight::Normal,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

pub(crate) const SANS_MEDIUM: Font = Font {
    family: Family::Name("Outfit"),
    weight: Weight::Medium,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

pub(crate) fn palette() -> Theme {
    static THEME: LazyLock<Theme> = LazyLock::new(|| {
        Theme::custom(
            "Lyra",
            iced::theme::Palette {
                background: BG,
                text: INK,
                primary: COPPER,
                success: Color::from_rgb8(0x8F, 0xB9, 0x8A),
                warning: COPPER,
                danger: Color::from_rgb8(0xD4, 0x6A, 0x6A),
            },
        )
    });
    THEME.clone()
}

pub(crate) fn muted<'a>(content: impl Into<Cow<'a, str>>) -> Label<'a> {
    text(content.into()).font(SANS).size(13).color(MUTED)
}

pub(crate) fn display<'a>(content: impl Into<Cow<'a, str>>, size: f32) -> Label<'a> {
    text(content.into())
        .font(DISPLAY)
        .size(size)
        .line_height(LineHeight::Relative(1.05))
        .shaping(Shaping::Advanced)
        .color(INK)
        .width(Length::Fill)
}

pub(crate) fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

#[derive(Clone, Copy)]
pub(crate) enum NavState {
    Rest,
    Current,
}

pub(crate) fn nav_style(_theme: &Theme, status: button::Status, state: NavState) -> button::Style {
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let background = match (state, hot) {
        (NavState::Current, _) => Some(Background::Color(HOVER)),
        (NavState::Rest, true) => Some(Background::Color(RAISED)),
        (NavState::Rest, false) => None,
    };
    button::Style {
        background,
        text_color: if matches!(state, NavState::Current) {
            COPPER
        } else {
            INK
        },
        border: Border {
            radius: 10.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn row_style(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(HOVER)),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color: INK,
        border: Border {
            radius: 12.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn quiet_style(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(HOVER)),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color: MUTED,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn copper_style(_theme: &Theme, status: button::Status) -> button::Style {
    let color = match status {
        button::Status::Pressed => Color::from_rgb8(0xC4, 0x84, 0x5A),
        button::Status::Hovered => Color::from_rgb8(0xF0, 0xB8, 0x90),
        button::Status::Active | button::Status::Disabled => COPPER,
    };
    button::Style {
        background: Some(Background::Color(color)),
        text_color: INK_DARK,
        border: Border {
            radius: 999.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn ghost_pill(_theme: &Theme, status: button::Status) -> button::Style {
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hot.then_some(Background::Color(HOVER)),
        text_color: INK,
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: LINE,
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn panel() -> container::Style {
    container::Style::default().background(BG)
}

pub(crate) fn raised() -> container::Style {
    container::Style {
        background: Some(Background::Color(RAISED)),
        border: Border {
            radius: 16.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        shadow: Shadow::default(),
        text_color: None,
        snap: true,
    }
}

pub(crate) fn art_shadow() -> container::Style {
    container::Style {
        background: None,
        border: Border::default(),
        shadow: Shadow {
            color: Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.38,
            },
            offset: Vector::new(0.0, 18.0),
            blur_radius: 40.0,
        },
        text_color: None,
        snap: true,
    }
}

pub(crate) fn seek_style(_theme: &Theme, _status: slider::Status) -> slider::Style {
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(COPPER), Background::Color(LINE)),
            width: 3.0,
            border: Border::default(),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 5.0 },
            background: Background::Color(INK),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

pub(crate) fn placeholder(letter: &str) -> container::Style {
    let _ = letter;
    container::Style {
        background: Some(Background::Color(HOVER)),
        text_color: Some(COPPER),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

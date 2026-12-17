use iced::widget::text::{LineHeight, Shaping};
use iced::widget::{
    button, column, container, image, row, scrollable, slider, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use super::{Activity, Lyra, Message, Page};
use crate::audio::Phase;
use crate::theme::{self, NavState, COPPER, FAINT, INK, LINE, MUTED, SANS, SANS_MEDIUM};

pub(super) fn view(app: &Lyra) -> Element<'_, Message> {
    let body = row![
        sidebar(app),
        column![content(app), player(app)].spacing(0.0)
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_theme| theme::panel())
        .into()
}

fn sidebar(app: &Lyra) -> Element<'_, Message> {
    let word = column![
        theme::display("Lyra", 34.0),
        text("YouTube Music").font(SANS).size(12).color(FAINT),
    ]
    .spacing(2.0);

    let search_state = if app.page == Page::Search {
        NavState::Current
    } else {
        NavState::Rest
    };
    let library_state = if app.page == Page::Library {
        NavState::Current
    } else {
        NavState::Rest
    };
    let nav = column![
        nav_button("Search", Message::Navigate(Page::Search), search_state),
        nav_button("Library", Message::Navigate(Page::Library), library_state),
    ]
    .spacing(4.0);

    let chip = match app.auth {
        ytm::SessionKind::Guest => "Guest",
        ytm::SessionKind::Cookie => "Cookie",
        _ => "Account",
    };

    container(
        column![
            word,
            nav,
            Space::new().height(Length::Fill),
            theme::muted(chip)
        ]
        .spacing(28.0)
        .height(Length::Fill),
    )
    .width(232.0)
    .height(Length::Fill)
    .padding([28_u16, 20_u16])
    .style(|_theme| theme::raised())
    .into()
}

fn nav_button(label: &str, message: Message, state: NavState) -> Element<'_, Message> {
    button(text(label).font(SANS_MEDIUM).size(15))
        .width(Length::Fill)
        .padding([10_u16, 14_u16])
        .on_press(message)
        .style(move |theme, status| theme::nav_style(theme, status, state))
        .into()
}

fn content(app: &Lyra) -> Element<'_, Message> {
    let page = match app.page {
        Page::Search => search_page(app),
        Page::Collection => collection_page(app),
        Page::Artist => artist_page(app),
        Page::Library => library_page(app),
        Page::Now => now_page(app),
    };
    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(
            iced::Padding::new(36.0)
                .top(28.0 + app.page_shift())
                .bottom(28.0),
        )
        .into()
}

fn search_page(app: &Lyra) -> Element<'_, Message> {
    let field = text_input("Search songs, albums, artists", &app.query)
        .id("search")
        .font(SANS)
        .size(16)
        .padding([14_u16, 16_u16])
        .on_input(Message::QueryChanged)
        .on_submit(Message::SubmitSearch);

    let mut sections = column![field].spacing(22.0).width(Length::Fill);
    if !app.status.is_empty() {
        sections = sections.push(theme::muted(app.status.clone()));
    }
    if app.search.songs.is_empty() && app.search.albums.is_empty() && app.search.artists.is_empty()
    {
        if app.activity != Activity::Searching {
            sections = sections.push(theme::muted("Type a title and press Enter."));
        }
    } else {
        if !app.search.songs.is_empty() {
            sections = sections.push(heading("Songs"));
            let tracks = app.search.songs.clone();
            for (index, track) in app.search.songs.iter().enumerate() {
                sections = sections.push(track_row(app, track, tracks.clone(), index));
            }
        }
        if !app.search.albums.is_empty() {
            sections = sections.push(heading("Albums"));
            let mut cards = row![].spacing(14.0);
            for album in &app.search.albums {
                cards = cards.push(album_card(app, album));
            }
            sections = sections.push(cards.wrap());
        }
        if !app.search.artists.is_empty() {
            sections = sections.push(heading("Artists"));
            let mut cards = row![].spacing(14.0);
            for artist in &app.search.artists {
                cards = cards.push(artist_card(app, artist));
            }
            sections = sections.push(cards.wrap());
        }
    }
    scrollable(sections).height(Length::Fill).into()
}

fn collection_page(app: &Lyra) -> Element<'_, Message> {
    let Some(collection) = &app.collection else {
        return status_or(app, "Opening…");
    };
    let tracks = collection.tracks.clone();
    let mut body = column![
        button(text("Back").font(SANS).size(13).color(MUTED))
            .on_press(Message::Back)
            .style(theme::quiet_style),
        row![
            cover(app, collection.art_url.as_deref(), 168.0, 12.0, 1.0),
            column![
                theme::display(collection.title.clone(), 40.0),
                theme::muted(collection.subtitle.clone()),
                button(
                    text("Play")
                        .font(SANS_MEDIUM)
                        .size(14)
                        .color(theme::INK_DARK)
                )
                .padding([8_u16, 18_u16])
                .on_press(Message::PlayTracks {
                    tracks: tracks.clone(),
                    index: 0
                })
                .style(theme::copper_style),
            ]
            .spacing(10.0),
        ]
        .spacing(22.0)
        .align_y(Alignment::Center),
    ]
    .spacing(18.0);
    for (index, track) in collection.tracks.iter().enumerate() {
        body = body.push(track_row(app, track, tracks.clone(), index));
    }
    if !app.status.is_empty() {
        body = body.push(theme::muted(app.status.clone()));
    }
    scrollable(body).height(Length::Fill).into()
}

fn artist_page(app: &Lyra) -> Element<'_, Message> {
    let Some(artist) = &app.artist else {
        return status_or(app, "Opening…");
    };
    let tracks = artist.songs.clone();
    let mut body = column![
        button(text("Back").font(SANS).size(13).color(MUTED))
            .on_press(Message::Back)
            .style(theme::quiet_style),
        row![
            cover(app, artist.art_url.as_deref(), 148.0, 74.0, 1.0),
            column![
                theme::display(artist.name.clone(), 42.0),
                theme::muted(artist.subscribers.clone()),
                button(
                    text("Play")
                        .font(SANS_MEDIUM)
                        .size(14)
                        .color(theme::INK_DARK)
                )
                .padding([8_u16, 18_u16])
                .on_press(Message::PlayTracks {
                    tracks: tracks.clone(),
                    index: 0
                })
                .style(theme::copper_style),
            ]
            .spacing(8.0),
        ]
        .spacing(22.0)
        .align_y(Alignment::Center),
        heading("Songs"),
    ]
    .spacing(16.0);
    for (index, track) in artist.songs.iter().enumerate() {
        body = body.push(track_row(app, track, tracks.clone(), index));
    }
    if !artist.albums.is_empty() {
        body = body.push(heading("Albums"));
        let mut cards = row![].spacing(14.0);
        for album in &artist.albums {
            cards = cards.push(album_card(app, album));
        }
        body = body.push(cards.wrap());
    }
    scrollable(body).height(Length::Fill).into()
}

fn library_page(app: &Lyra) -> Element<'_, Message> {
    if app.auth == ytm::SessionKind::Guest {
        return guest_library(app);
    }
    let Some(library) = &app.library else {
        return status_or(app, "Loading library…");
    };
    let liked = library.liked.clone();
    let mut body = column![row![
        theme::display("Library", 36.0),
        Space::new().width(Length::Fill),
        button(text("Sign out").font(SANS).size(13).color(INK))
            .padding([8_u16, 14_u16])
            .on_press(Message::SignOut)
            .style(theme::ghost_pill),
    ]
    .align_y(Alignment::Center),]
    .spacing(18.0);
    if !library.playlists.is_empty() {
        body = body.push(heading("Playlists"));
        let mut cards = row![].spacing(14.0);
        for playlist in &library.playlists {
            cards = cards.push(playlist_card(app, playlist));
        }
        body = body.push(cards.wrap());
    }
    if !liked.is_empty() {
        body = body.push(heading("Liked songs"));
        for (index, track) in library.liked.iter().enumerate() {
            body = body.push(track_row(app, track, liked.clone(), index));
        }
    }
    if library.playlists.is_empty() && liked.is_empty() {
        body = body.push(theme::muted("This library is empty."));
    }
    if !app.status.is_empty() {
        body = body.push(theme::muted(app.status.clone()));
    }
    scrollable(body).height(Length::Fill).into()
}

fn guest_library(app: &Lyra) -> Element<'_, Message> {
    let mut body = column![
        theme::display("Your library", 36.0),
        theme::muted("Guest search and playback already work. Sign in to open liked songs and playlists."),
        theme::muted("Paste the Cookie header from music.youtube.com. It must include SAPISID."),
        text_input("SAPISID=…; HSID=…", &app.cookie_input).id("cookie")
            .font(SANS)
            .padding([12_u16, 14_u16])
            .secure(true)
            .on_input(Message::CookieChanged)
            .on_submit(Message::SaveCookie),
        row![
            button(text("Use cookie").font(SANS_MEDIUM).size(14).color(theme::INK_DARK))
                .padding([8_u16, 16_u16])
                .on_press(Message::SaveCookie)
                .style(theme::copper_style),
        ]
        .spacing(10.0),
        theme::muted("Or a Netscape/header file on disk."),
        text_input("/path/to/cookie.txt", &app.cookie_path).id("cookie-path")
            .font(SANS)
            .padding([12_u16, 14_u16])
            .on_input(Message::CookiePathChanged)
            .on_submit(Message::LoadCookieFile),
        button(text("Load file").font(SANS).size(14).color(INK))
            .padding([8_u16, 16_u16])
            .on_press(Message::LoadCookieFile)
            .style(theme::ghost_pill),
        theme::muted("OAuth uses a Google client you own. Set LYRA_OAUTH_CLIENT_ID and LYRA_OAUTH_CLIENT_SECRET."),
    ]
    .spacing(12.0);
    if app.oauth_url.is_empty() {
        body = body.push(
            button(text("Start OAuth").font(SANS).size(14).color(INK))
                .padding([8_u16, 16_u16])
                .on_press(Message::StartOauth)
                .style(theme::ghost_pill),
        );
    } else {
        body = body.push(theme::display(app.oauth_code.clone(), 28.0));
        body = body.push(
            row![
                button(text("Open browser").font(SANS).size(14).color(INK))
                    .padding([8_u16, 16_u16])
                    .on_press(Message::OpenOauthUrl)
                    .style(theme::ghost_pill),
                button(
                    text("Finish sign-in")
                        .font(SANS_MEDIUM)
                        .size(14)
                        .color(theme::INK_DARK)
                )
                .padding([8_u16, 16_u16])
                .on_press(Message::FinishOauth)
                .style(theme::copper_style),
            ]
            .spacing(10.0),
        );
    }
    if !app.status.is_empty() {
        body = body.push(theme::muted(app.status.clone()));
    }
    scrollable(body).height(Length::Fill).into()
}

fn now_page(app: &Lyra) -> Element<'_, Message> {
    let Some(track) = app.current() else {
        return column![
            button(text("Back").font(SANS).size(13).color(MUTED))
                .on_press(Message::Back)
                .style(theme::quiet_style),
            theme::display("Nothing playing", 42.0),
            theme::muted("Search for a song and press play."),
        ]
        .spacing(12.0)
        .into();
    };
    let duration = app.shown_duration();
    let position = app.shown_position();
    let span = duration.as_secs_f32().max(1.0);
    let value = position.as_secs_f32().clamp(0.0, span);
    let fade = app.art_fade();
    let upcoming = app.index.map_or(0, |index| index.saturating_add(1));
    let mut next = column![].spacing(6.0).width(Length::Fill);
    for (index, item) in app.queue.iter().enumerate().skip(upcoming).take(6) {
        let queue = app.queue.clone();
        next = next.push(track_row(app, item, queue, index));
    }
    scrollable(
        column![
            button(text("Back").font(SANS).size(13).color(MUTED))
                .on_press(Message::Back)
                .style(theme::quiet_style),
            column![
                cover(app, track.art_url.as_deref(), 380.0, 22.0, fade),
                text(track.title.clone())
                    .font(theme::DISPLAY)
                    .size(52.0)
                    .line_height(LineHeight::Relative(1.02))
                    .shaping(Shaping::Advanced)
                    .color(theme::with_alpha(theme::INK, fade))
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
                text(track.artist.clone())
                    .font(SANS)
                    .size(18.0)
                    .shaping(Shaping::Advanced)
                    .color(theme::with_alpha(MUTED, fade))
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
                text(track.album.clone())
                    .font(SANS)
                    .size(13.0)
                    .color(theme::with_alpha(FAINT, fade))
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
            ]
            .spacing(14.0)
            .align_x(Alignment::Center)
            .width(Length::Fill),
            column![
                slider(0.0..=span, value, Message::SeekDrag)
                    .step(0.25_f32)
                    .on_release(Message::SeekCommit)
                    .width(Length::Fill)
                    .style(theme::seek_style),
                row![
                    theme::muted(super::clock(position)),
                    Space::new().width(Length::Fill),
                    theme::muted(super::clock(duration)),
                ],
            ]
            .spacing(8.0)
            .width(Length::Fill)
            .padding(iced::Padding::new(0.0).left(48.0).right(48.0)),
            heading("Up next"),
            next,
        ]
        .spacing(22.0)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn player(app: &Lyra) -> Element<'_, Message> {
    let title = app
        .current()
        .map_or_else(|| "Lyra".to_owned(), |track| track.title.clone());
    let artist = app
        .current()
        .map(|track| track.artist.clone())
        .unwrap_or_default();
    let art = app.current().and_then(|track| track.art_url.clone());
    let playing = app.player.phase() == Phase::Playing;
    let mark = if playing { "Pause" } else { "Play" };
    let duration = app.shown_duration();
    let position = app.shown_position();
    let span = duration.as_secs_f32().max(1.0);
    let value = position.as_secs_f32().clamp(0.0, span);

    container(
        column![
            slider(0.0..=span, value, Message::SeekDrag)
                .step(0.25_f32)
                .on_release(Message::SeekCommit)
                .width(Length::Fill)
                .style(theme::seek_style),
            row![
                button(cover(app, art.as_deref(), 56.0, 8.0, app.art_fade()))
                    .on_press(Message::Navigate(Page::Now))
                    .style(theme::quiet_style),
                button(
                    column![
                        text(title)
                            .font(theme::DISPLAY)
                            .size(16.0)
                            .line_height(LineHeight::Relative(1.05))
                            .shaping(Shaping::Advanced)
                            .color(INK),
                        text(artist)
                            .font(SANS)
                            .size(12.0)
                            .shaping(Shaping::Advanced)
                            .color(MUTED),
                    ]
                    .spacing(1.0)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .on_press(Message::Navigate(Page::Now))
                .style(theme::quiet_style),
                theme::muted(super::clock(position)),
                transport("Prev", Message::Previous),
                button(text(mark).font(SANS_MEDIUM).size(14).color(theme::INK_DARK))
                    .padding([8_u16, 16_u16])
                    .on_press(Message::Toggle)
                    .style(theme::copper_style),
                transport("Next", Message::Next),
                slider(0.0..=1.0, app.volume, Message::Volume)
                    .step(0.01_f32)
                    .width(110.0)
                    .style(theme::seek_style),
            ]
            .spacing(12.0)
            .align_y(Alignment::Center),
        ]
        .spacing(8.0),
    )
    .width(Length::Fill)
    .padding(
        iced::Padding::new(0.0)
            .top(8.0)
            .right(24.0)
            .bottom(16.0)
            .left(24.0),
    )
    .style(|_theme| container_line())
    .into()
}

fn transport(label: &str, message: Message) -> Element<'_, Message> {
    button(text(label).font(SANS).size(13).color(INK))
        .padding([8_u16, 10_u16])
        .on_press(message)
        .style(theme::quiet_style)
        .into()
}

fn track_row<'a>(
    app: &'a Lyra,
    track: &'a ytm::Track,
    tracks: Vec<ytm::Track>,
    index: usize,
) -> Element<'a, Message> {
    let active = app
        .current()
        .is_some_and(|current| current.video_id == track.video_id);
    let title_color = if active { COPPER } else { INK };
    button(
        row![
            cover(app, track.art_url.as_deref(), 46.0, 6.0, 1.0),
            column![
                text(track.title.clone())
                    .font(SANS_MEDIUM)
                    .size(15)
                    .shaping(Shaping::Advanced)
                    .color(title_color),
                text(format!("{}  {}", track.artist, track.album))
                    .font(SANS)
                    .size(12)
                    .color(MUTED),
            ]
            .spacing(2.0)
            .width(Length::Fill),
            text(track.duration_label.clone())
                .font(SANS)
                .size(12)
                .color(FAINT),
        ]
        .spacing(12.0)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8_u16, 10_u16])
    .on_press(Message::PlayTracks { tracks, index })
    .style(theme::row_style)
    .into()
}

fn album_card<'a>(app: &'a Lyra, album: &'a ytm::AlbumSummary) -> Element<'a, Message> {
    button(
        column![
            cover(app, album.art_url.as_deref(), 148.0, 10.0, 1.0),
            text(album.title.clone())
                .font(SANS_MEDIUM)
                .size(14)
                .color(INK),
            text(format!("{}  {}", album.artist, album.year))
                .font(SANS)
                .size(12)
                .color(MUTED),
        ]
        .spacing(8.0)
        .width(148.0),
    )
    .padding(8)
    .on_press(Message::OpenAlbum(album.album_id.clone()))
    .style(theme::row_style)
    .into()
}

fn artist_card<'a>(app: &'a Lyra, artist: &'a ytm::ArtistSummary) -> Element<'a, Message> {
    button(
        column![
            cover(app, artist.art_url.as_deref(), 148.0, 74.0, 1.0),
            text(artist.name.clone())
                .font(SANS_MEDIUM)
                .size(14)
                .color(INK),
            text(artist.subscribers.clone())
                .font(SANS)
                .size(12)
                .color(MUTED),
        ]
        .spacing(8.0)
        .width(148.0)
        .align_x(Alignment::Center),
    )
    .padding(8)
    .on_press(Message::OpenArtist(artist.artist_id.clone()))
    .style(theme::row_style)
    .into()
}

fn playlist_card<'a>(app: &'a Lyra, playlist: &'a ytm::PlaylistSummary) -> Element<'a, Message> {
    button(
        column![
            cover(app, playlist.art_url.as_deref(), 148.0, 10.0, 1.0),
            text(playlist.title.clone())
                .font(SANS_MEDIUM)
                .size(14)
                .color(INK),
            text(playlist.author.clone())
                .font(SANS)
                .size(12)
                .color(MUTED),
        ]
        .spacing(8.0)
        .width(148.0),
    )
    .padding(8)
    .on_press(Message::OpenPlaylist {
        id: playlist.playlist_id.clone(),
        title: playlist.title.clone(),
        subtitle: playlist.author.clone(),
    })
    .style(theme::row_style)
    .into()
}

fn cover<'a>(
    app: &'a Lyra,
    url: Option<&str>,
    size: f32,
    radius: f32,
    opacity: f32,
) -> Element<'a, Message> {
    if let Some(handle) = url.and_then(|url| app.art.get(url)) {
        return container(
            image::Image::new(handle.clone())
                .width(size)
                .height(size)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(radius)
                .opacity(opacity),
        )
        .style(|_theme| theme::art_shadow())
        .into();
    }
    let letter = url.and_then(|url| url.chars().next()).unwrap_or(' ');
    container(
        text(letter.to_string())
            .font(SANS_MEDIUM)
            .size(size / 3.0)
            .color(COPPER),
    )
    .width(size)
    .height(size)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_theme| {
        let mut style = theme::placeholder("");
        style.border.radius = radius.into();
        style
    })
    .into()
}

fn heading(label: &str) -> Element<'_, Message> {
    text(label).font(SANS_MEDIUM).size(13).color(COPPER).into()
}

fn status_or<'a>(app: &'a Lyra, fallback: &'a str) -> Element<'a, Message> {
    let label = if app.status.is_empty() {
        fallback
    } else {
        app.status.as_str()
    };
    theme::muted(label).into()
}

fn container_line() -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(theme::BG)),
        border: iced::Border {
            radius: 0.0.into(),
            width: 1.0,
            color: LINE,
        },
        ..Default::default()
    }
}

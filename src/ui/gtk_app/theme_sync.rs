use gtk4::gdk_pixbuf;
use gtk4::gio;
use gtk4::gio::prelude::{FileExt, FileMonitorExt};
use gtk4::glib;
use std::rc::Rc;

pub fn setup_theme_monitor(
    css_provider: &gtk4::CssProvider,
    current_palette: &Rc<std::cell::RefCell<crate::server::theme::ThemePalette>>,
    picture_weak: Option<gtk4::glib::WeakRef<gtk4::Picture>>,
    stream_url: &str,
) -> Vec<gio::FileMonitor> {
    let mut monitors = Vec::new();
    let state_home = crate::config::xdg_state_home();
    let theme_dir = state_home.join("omarchy/current/theme");
    let current_dir = state_home.join("omarchy/current");

    let css_provider = css_provider.clone();
    let current_palette = current_palette.clone();
    let stream_url = stream_url.to_string();

    let reload_theme = Rc::new(move || {
        let new_palette = crate::server::theme::ThemePalette::load_current();
        if new_palette != *current_palette.borrow() {
            *current_palette.borrow_mut() = new_palette.clone();
            apply_theme(&css_provider, &new_palette);

            if let Some(ref p_weak) = picture_weak {
                if let Some(pic) = p_weak.upgrade() {
                    if let Ok(svg_data) = new_palette.generate_qr_svg(&stream_url) {
                        let bytes = glib::Bytes::from(svg_data.as_bytes());
                        let stream = gio::MemoryInputStream::from_bytes(&bytes);
                        if let Ok(pixbuf) = gdk_pixbuf::Pixbuf::from_stream_at_scale(
                            &stream,
                            200,
                            200,
                            true,
                            None::<&gio::Cancellable>,
                        ) {
                            pic.set_pixbuf(Some(&pixbuf));
                        }
                    }
                }
            }
        }
    });

    for path in [&current_dir, &theme_dir] {
        if path.exists() {
            let file = gio::File::for_path(path);
            if let Ok(monitor) =
                file.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
            {
                let cb = reload_theme.clone();
                let debounce_id = Rc::new(std::cell::RefCell::new(None::<glib::SourceId>));
                let debounce_id_clone = debounce_id.clone();

                monitor.connect_changed(move |_, _, _, _| {
                    if let Some(id) = debounce_id_clone.borrow_mut().take() {
                        id.remove();
                    }
                    let cb_inner = cb.clone();
                    let id = glib::timeout_add_local_once(
                        std::time::Duration::from_millis(80),
                        move || {
                            cb_inner();
                        },
                    );
                    *debounce_id_clone.borrow_mut() = Some(id);
                });
                monitors.push(monitor);
            }
        }
    }

    monitors
}

pub fn build_theme_css(palette: &crate::server::theme::ThemePalette) -> String {
    let accent_fg = if palette.mode == "light" {
        "#ffffff"
    } else {
        &palette.darker_background
    };
    format!(
        r#"
@define-color window_bg_color {bg};
@define-color window_fg_color {fg};
@define-color view_bg_color {bg};
@define-color view_fg_color {fg};
@define-color headerbar_bg_color {dark_bg};
@define-color headerbar_fg_color {fg};
@define-color card_bg_color {card_bg};
@define-color card_fg_color {fg};
@define-color accent_color {accent};
@define-color accent_bg_color {accent};
@define-color accent_fg_color {accent_fg};

window, window.background, .background, preferencespage, scrolledwindow, viewport {{
    background-color: {bg};
    color: {fg};
}}

headerbar {{
    background-color: {dark_bg};
    color: {fg};
}}

.boxed-list, row {{
    background-color: {card_bg};
    color: {fg};
}}
"#,
        bg = palette.background,
        fg = palette.bright_foreground,
        dark_bg = palette.dark_background,
        card_bg = palette.lighter_background,
        accent = palette.accent,
        accent_fg = accent_fg,
    )
}

pub fn apply_theme(provider: &gtk4::CssProvider, palette: &crate::server::theme::ThemePalette) {
    let style_manager = adw::StyleManager::default();
    if palette.mode == "light" {
        style_manager.set_color_scheme(adw::ColorScheme::ForceLight);
    } else {
        style_manager.set_color_scheme(adw::ColorScheme::ForceDark);
    }
    let css = build_theme_css(palette);
    provider.load_from_data(&css);
}

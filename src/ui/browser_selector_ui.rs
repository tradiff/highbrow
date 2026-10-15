use crate::config::{BrowserConfig, Config, domain_pattern, remember_selection};
use crate::utils;
use gtk4::gdk;
use gtk4::glib::timeout_add_seconds_local;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, EventControllerKey, Image,
    Label, Orientation, glib, prelude::*,
};
use std::rc::Rc;
use utils::launcher::spawn_browser;

pub struct BrowserSelectorUi;

impl BrowserSelectorUi {
    pub fn show(app: &Application, url: &str, config: &Config) {
        let window = ApplicationWindow::builder()
            .application(app)
            .title("Select Browser - Highbrow")
            .icon_name("highbrow")
            .build();

        let vbox = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(15)
            .margin_top(20)
            .margin_bottom(20)
            .margin_start(20)
            .margin_end(20)
            .build();
        window.set_child(Some(&vbox));

        let truncated_url = if url.len() > 75 {
            format!("{}...", &url[..75])
        } else {
            url.to_string()
        };

        let url_label = Label::new(Some(&truncated_url));
        url_label.set_tooltip_text(Some(url));
        url_label.add_css_class("url-label");
        url_label.set_selectable(true);
        vbox.append(&url_label);

        let instructions = Label::new(Some(
            "Select a browser, Ctrl+C to copy the URL, or Escape to cancel",
        ));
        instructions.add_css_class("dim-label");
        vbox.append(&instructions);

        let remember = CheckButton::with_label("Remember selection for this domain");
        let pattern = domain_pattern(url);
        remember.set_sensitive(pattern.is_some());
        if pattern.is_none() {
            remember.set_tooltip_text(Some("Only HTTP and HTTPS URLs can be remembered"));
        }
        vbox.append(&remember);

        let container = GtkBox::new(Orientation::Horizontal, 10);
        let config = Rc::new(config.clone());
        for browser in &config.browsers {
            let button = Self::create_browser_button(browser);
            let browser = browser.clone();
            let config = Rc::clone(&config);
            let url = url.to_string();
            let app = app.clone();
            let remember = remember.clone();
            let pattern = pattern.clone();
            let window = window.downgrade();

            button.connect_clicked(move |_| {
                if remember.is_active()
                    && let Some(pattern) = &pattern
                    && let Err(error) = remember_selection(&config, &browser, pattern)
                {
                    utils::dialog::show_message_dialog(
                        &format!(
                            "{}\nUncheck 'Remember selection' to open without saving.",
                            error
                        ),
                        gtk4::MessageType::Error,
                        "Could not remember selection",
                        window.upgrade().as_ref(),
                    );
                    return;
                }
                spawn_browser(&browser.command, &url);
                app.quit();
            });
            container.append(&button);
        }
        vbox.append(&container);

        Self::setup_keyboard_shortcuts(&window, app, url, &url_label);
        window.present();
    }

    fn create_browser_button(browser: &BrowserConfig) -> Button {
        let button = Button::builder().build();
        button.add_css_class("browser-button");

        let content = GtkBox::new(Orientation::Vertical, 8);
        let image = Image::from_icon_name(&browser.icon_name);
        image.set_pixel_size(92);
        content.append(&image);
        let label = Label::new(Some(&browser.label));
        label.set_use_underline(true);
        content.append(&label);
        button.set_child(Some(&content));

        button
    }

    fn setup_keyboard_shortcuts(
        window: &ApplicationWindow,
        app: &Application,
        url: &str,
        label: &Label,
    ) {
        let key_controller = EventControllerKey::new();
        key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let app_clone = app.clone();
        let url_clone = url.to_string();
        let label_clone = label.clone();

        key_controller.connect_key_pressed(move |_, keyval, _, modifiers| match keyval {
            gdk::Key::Escape => {
                app_clone.quit();
                glib::Propagation::Stop
            }
            _ if keyval.to_lower() == gdk::Key::c
                && modifiers.contains(gdk::ModifierType::CONTROL_MASK) =>
            {
                if let Some(display) = gdk::Display::default() {
                    display.clipboard().set_text(&url_clone);
                    Self::show_status_message(&label_clone, "URL copied to clipboard");
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        window.add_controller(key_controller);
    }

    fn show_status_message(status_label: &Label, message: &str) {
        let original_text = status_label.text().to_string();
        status_label.set_text(message);
        status_label.add_css_class("status-success");

        let status_label_clone = status_label.clone();
        timeout_add_seconds_local(1, move || {
            status_label_clone.set_text(&original_text);
            status_label_clone.remove_css_class("status-success");
            glib::ControlFlow::Break
        });
    }
}

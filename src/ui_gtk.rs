//! The single sync screen of the application — GTK4 front-end, the Linux
//! edition. Native widgets, fonts, theming (light/dark) and the folder
//! dialog come from GTK/Adwaita; all sync behaviour is driven by the shared
//! [`Session`] orchestration, so the Linux edition and the egui editions
//! (Windows/macOS) cannot drift in behaviour, only in widgets.
//!
//! The screen is one column: the inputs stay on screen while a sync runs
//! (disabled), the progress area appears below them and the controls are
//! re-enabled when the sync finishes or is cancelled.
//!
//! The egui front-end (`ui.rs`) serves Windows and macOS; the Android app is
//! a separate pure-Kotlin project under `android/`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use gtk::{
    Application, ApplicationWindow, Box, Button, CssProvider, Entry, FileDialog, Label,
    Orientation, ProgressBar, ScrolledWindow, TextView,
};

use crate::session;
use crate::storage::NativeFs;

/// Small styling additions on top of Adwaita (error colour, dimmed hints,
/// monospace error log). Everything else is plain native GTK.
const CSS: &str = "
.error { color: #c01c28; }
.dim { opacity: 0.7; }
.mono { font-family: monospace; }
";

/// Runs the GTK application to completion.
pub fn run() {
    let app = Application::builder()
        .application_id("com.ruddo.nextcloudalbumsync")
        .build();
    app.connect_activate(build_ui);
    app.run();
}

/// All widget handles the refresh loop and the callbacks touch.
struct Widgets {
    // Inputs (disabled while a sync runs).
    entry: Entry,
    folder_button: Button,
    folder_label: Label,
    error_label: Label,
    hint_label: Label,
    sync_button: Button,
    cancel_button: Button,
    // Progress area (hidden until a sync started).
    progress_box: Box,
    progress: ProgressBar,
    counts_label: Label,
    status_label: Label,
    reminder_label: Label,
    errors_header: Label,
    errors_view: TextView,
    errors_scroll: ScrolledWindow,
}

fn build_ui(app: &Application) {
    let display = gtk::gdk::Display::default().expect("no display");
    let provider = CssProvider::new();
    provider.load_from_data(CSS);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let shutdown: Arc<std::sync::Mutex<Option<session::RunningSync>>> =
        Arc::new(std::sync::Mutex::new(None));
    let session = Rc::new(RefCell::new(session::Session::new(shutdown)));

    let window = ApplicationWindow::builder()
        .application(app)
        .title("Nextcloud Album Sync")
        .default_width(520)
        .default_height(400)
        .build();

    // ---- the single column: inputs, run controls, progress, error log ----
    let root = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .build();
    root.set_margin_top(18);
    root.set_margin_bottom(18);
    root.set_margin_start(24);
    root.set_margin_end(24);

    let intro = Label::new(Some(
        "Download a Memories album (shared via public link) to a local folder.",
    ));
    intro.add_css_class("dim");
    intro.set_wrap(true);
    intro.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    intro.set_xalign(0.0);

    let link_label = Label::new(Some("Nextcloud share link:"));
    link_label.set_halign(gtk::Align::Start);
    let entry = Entry::builder().hexpand(true).build();
    entry.set_placeholder_text(Some("https://cloud.example.com/apps/memories/a/…"));

    let folder_button = Button::with_label("Choose folder…");
    let folder_label = Label::new(Some("no folder selected"));
    folder_label.add_css_class("dim");
    folder_label.set_hexpand(true);
    folder_label.set_halign(gtk::Align::Start);
    folder_label.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    let folder_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    folder_row.append(&folder_button);
    folder_row.append(&folder_label);

    let error_label = Label::new(Some(""));
    error_label.add_css_class("error");
    error_label.set_wrap(true);
    error_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    error_label.set_xalign(0.0);
    error_label.set_visible(false);

    let hint_label = Label::new(Some(
        "Paste the share link and select a target folder to enable Synchronize.",
    ));
    hint_label.add_css_class("dim");
    hint_label.set_wrap(true);
    hint_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    hint_label.set_xalign(0.0);

    let sync_button = Button::with_label("Synchronize");
    sync_button.add_css_class("suggested-action");
    let cancel_button = Button::with_label("Cancel");
    cancel_button.set_visible(false);
    let run_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    run_row.append(&sync_button);
    run_row.append(&cancel_button);

    // ---- progress area (hidden until a sync started) ----
    let progress_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .build();
    progress_box.set_visible(false);

    let progress = ProgressBar::new();
    progress.set_hexpand(true);
    let counts_label = Label::new(Some(""));
    counts_label.set_wrap(true);
    counts_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    counts_label.set_xalign(0.0);
    let status_label = Label::new(Some(""));
    status_label.set_wrap(true);
    status_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    status_label.set_xalign(0.0);
    let reminder_label = Label::new(Some(
        "Do not exit the app while synchronizing — exiting interrupts the transfer.",
    ));
    reminder_label.add_css_class("dim");
    reminder_label.set_wrap(true);
    reminder_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    reminder_label.set_xalign(0.0);
    reminder_label.set_visible(false);

    progress_box.append(&progress);
    progress_box.append(&counts_label);
    progress_box.append(&status_label);
    progress_box.append(&reminder_label);

    // ---- error log ----
    let errors_header = Label::new(Some(""));
    errors_header.add_css_class("error");
    errors_header.set_halign(gtk::Align::Start);
    errors_header.set_visible(false);
    let errors_view = TextView::new();
    errors_view.set_editable(false);
    errors_view.set_monospace(true);
    errors_view.set_wrap_mode(gtk::WrapMode::WordChar);
    let errors_scroll = ScrolledWindow::new();
    errors_scroll.set_max_content_height(200);
    errors_scroll.set_propagate_natural_height(true);
    errors_scroll.set_vexpand(false);
    errors_scroll.set_child(Some(&errors_view));
    errors_scroll.set_visible(false);

    root.append(&intro);
    root.append(&link_label);
    root.append(&entry);
    root.append(&folder_row);
    root.append(&error_label);
    root.append(&hint_label);
    root.append(&run_row);
    root.append(&progress_box);
    root.append(&errors_header);
    root.append(&errors_scroll);

    window.set_child(Some(&root));

    let widgets = Rc::new(Widgets {
        entry: entry.clone(),
        folder_button: folder_button.clone(),
        folder_label: folder_label.clone(),
        error_label: error_label.clone(),
        hint_label: hint_label.clone(),
        sync_button: sync_button.clone(),
        cancel_button: cancel_button.clone(),
        progress_box: progress_box.clone(),
        progress: progress.clone(),
        counts_label: counts_label.clone(),
        status_label: status_label.clone(),
        reminder_label: reminder_label.clone(),
        errors_header: errors_header.clone(),
        errors_view: errors_view.clone(),
        errors_scroll: errors_scroll.clone(),
    });

    // ---- refresh: re-render the widgets from the session snapshot ----
    let refresh = {
        let session = Rc::clone(&session);
        let widgets = Rc::clone(&widgets);
        move || {
            // Poll first: this drains the worker's final outcome and samples
            // the transfer rate — without it the rate stays 0 and the
            // finished message lacks the per-run download count.
            let mut session = session.borrow_mut();
            session.poll();
            let snap = session.snapshot();
            let busy = session.busy();
            let started = session.started();

            // Inputs stay on screen, disabled while a sync runs.
            widgets.entry.set_sensitive(!busy);
            widgets.folder_button.set_sensitive(!busy);
            widgets.sync_button.set_sensitive(!busy && session.inputs_ready());
            widgets
                .sync_button
                .set_label(if busy { "Synchronizing…" } else { "Synchronize" });
            widgets.hint_label.set_visible(!started && !busy && !session.inputs_ready());
            match session.input_error() {
                Some(err) => {
                    widgets.error_label.set_text(err);
                    widgets.error_label.set_visible(true);
                }
                None => widgets.error_label.set_visible(false),
            }
            widgets
                .folder_label
                .set_text(session.target_desc().unwrap_or("no folder selected"));

            // Progress area.
            widgets.progress_box.set_visible(started);
            widgets.progress.set_fraction(match snap.phase {
                session::Phase::Listing => -1.0, // pulse mode
                _ => session::progress_fraction(&snap).clamp(0.0, 1.0) as f64,
            });
            // One status line: the counts, plus rate and ETA while
            // downloading (the shared `status_line`); the label wraps when
            // the window is narrow.
            let counts = if snap.phase == session::Phase::Listing {
                "Listing album files…".to_string()
            } else {
                session::status_line(&snap, session.rate())
            };
            widgets.counts_label.set_text(&counts);
            widgets.cancel_button.set_visible(busy);
            widgets.reminder_label.set_visible(busy);
            if !busy {
                let mut status = match snap.phase {
                    session::Phase::Finished => {
                        let mut msg = format!(
                            "Download finished — {} file(s), {} total.",
                            snap.total_files,
                            session::fmt_bytes(snap.total_bytes)
                        );
                        if let Some(o) = session.outcome() {
                            msg += &format!(
                                " {} file(s) downloaded this run.",
                                o.downloaded_files
                            );
                        }
                        msg
                    }
                    session::Phase::Failed => {
                        "Sync failed — see the error log below.".to_string()
                    }
                    session::Phase::Cancelled => "Cancelled".to_string(),
                    _ => String::new(),
                };
                if snap.phase == session::Phase::Finished && !snap.errors.is_empty() {
                    status += &format!(
                        " {} error(s) occurred — see the log below.",
                        snap.errors.len()
                    );
                }
                widgets.status_label.set_text(&status);
            }
            let has_errors = !snap.errors.is_empty();
            widgets.errors_header.set_visible(has_errors);
            widgets.errors_scroll.set_visible(has_errors);
            if has_errors {
                widgets
                    .errors_header
                    .set_text(&format!("Errors ({})", snap.errors.len()));
                let body = snap.errors.join("\n");
                widgets.errors_view.buffer().set_text(&body);
            }
        }
    };

    // ---- callbacks ----
    {
        let session = Rc::clone(&session);
        let refresh = refresh.clone();
        entry.connect_changed(move |entry| {
            {
                let mut session = session.borrow_mut();
                *session.share_url_mut() = entry.text().to_string();
                // The previous run's result described the old link.
                session.clear_results();
            }
            refresh();
        });
    }
    {
        let session = Rc::clone(&session);
        let refresh = refresh.clone();
        let window_for_dialog = window.clone();
        folder_button.connect_clicked(move |_| {
            let dialog = FileDialog::new();
            let session = Rc::clone(&session);
            let window = window_for_dialog.clone();
            // Clone inside the handler: the connect closure is an `Fn`, so
            // the inner (owned) callback must clone rather than move.
            let cb_refresh = refresh.clone();
            dialog.select_folder(
                Some(&window),
                None::<&gtk::gio::Cancellable>,
                move |result| {
                    match result {
                        Ok(file) => {
                            if let Some(path) = file.path() {
                                let mut session = session.borrow_mut();
                                match NativeFs::new(path) {
                                    Ok(fs) => session.set_target(fs),
                                    Err(e) => session.set_input_error(e),
                                };
                                // The previous run's result described the
                                // old folder.
                                session.clear_results();
                            }
                        }
                        Err(e) => session.borrow_mut().set_input_error(e.to_string()),
                    }
                    cb_refresh();
                },
            );
        });
    }
    {
        let session = Rc::clone(&session);
        let refresh = refresh.clone();
        sync_button.connect_clicked(move |_| {
            session.borrow_mut().start();
            refresh();
        });
    }
    {
        let session = Rc::clone(&session);
        cancel_button.connect_clicked(move |_| {
            session.borrow_mut().cancel();
        });
    }
    {
        // Closing the window interrupts a running sync and waits (bounded)
        // for the worker to clean up, like the egui front-end.
        let session = Rc::clone(&session);
        window.connect_close_request(move |win| {
            let mut session = session.borrow_mut();
            if session.has_running() {
                session.cancel();
                if let Some(running) = session.take_running() {
                    drop(session);
                    session::wait_for_shutdown(running);
                    win.destroy();
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }

    window.present();
    refresh();

    // Poll the session a few times per second (the UI clock).
    glib::timeout_add_local(std::time::Duration::from_millis(150), {
        let refresh = refresh;
        move || {
            refresh();
            glib::ControlFlow::Continue
        }
    });
}
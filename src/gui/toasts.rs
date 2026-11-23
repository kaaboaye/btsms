//! Toasts shown at the top of the window, just under the header bars.
//!
//! `AdwToastOverlay` always puts toasts at the bottom edge, where they cover the message
//! compose box. This copies its look (`.top-toast` in `style.rs`) and behaviour: one toast at a
//! time, the rest wait in a queue, each stays for a few seconds (longer while hovered) or until
//! dismissed, and screen readers announce it.

use gtk4::prelude::*;
use gtk4::{glib, pango};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// How long a toast stays on screen, as with `adw::Toast::timeout(4)`.
const TIMEOUT: Duration = Duration::from_secs(4);

/// The toast on screen and the ones waiting for it.
#[derive(Debug, Default)]
struct ToastQueue {
    current: Option<String>,
    pending: VecDeque<String>,
}

impl ToastQueue {
    /// Adds a toast. Returns it when nothing is on screen, meaning it should be shown now.
    /// A text that is already shown or waiting is not queued again.
    fn push(&mut self, text: &str) -> Option<String> {
        if self.current.is_none() {
            self.current = Some(text.to_owned());
            return self.current.clone();
        }
        if self.current.as_deref() != Some(text) && !self.pending.iter().any(|t| t == text) {
            self.pending.push_back(text.to_owned());
        }
        None
    }

    /// The current toast has gone away. Returns the next one to show, if any.
    fn finish(&mut self) -> Option<String> {
        self.current = self.pending.pop_front();
        self.current.clone()
    }
}

pub struct Toasts {
    revealer: gtk4::Revealer,
    label: gtk4::Label,
    queue: RefCell<ToastQueue>,
    timeout: RefCell<Option<glib::SourceId>>,
}

impl Toasts {
    pub fn new() -> Rc<Self> {
        let label = gtk4::Label::builder()
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .max_width_chars(60)
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .build();
        let close = gtk4::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Dismiss")
            .valign(gtk4::Align::Center)
            .focus_on_click(false)
            .css_classes(["circular", "flat"])
            .build();
        let toast = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .css_classes(["top-toast"])
            .build();
        toast.append(&label);
        toast.append(&close);
        let revealer = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Start)
            .child(&toast)
            .build();

        let this = Rc::new(Self {
            revealer,
            label,
            queue: RefCell::default(),
            timeout: RefCell::default(),
        });

        let weak = Rc::downgrade(&this);
        close.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.hide();
            }
        });
        // Like AdwToast: the timer stops while the pointer is over the toast.
        let hover = gtk4::EventControllerMotion::new();
        let weak = Rc::downgrade(&this);
        hover.connect_enter(move |_, _, _| {
            if let Some(this) = weak.upgrade() {
                this.stop_timer();
            }
        });
        let weak = Rc::downgrade(&this);
        hover.connect_leave(move |_| {
            if let Some(this) = weak.upgrade()
                && this.revealer.reveals_child()
            {
                this.start_timer();
            }
        });
        toast.add_controller(hover);
        // The next toast waits until the slide-up of the previous one has finished.
        let weak = Rc::downgrade(&this);
        this.revealer
            .connect_child_revealed_notify(move |revealer| {
                if !revealer.reveals_child()
                    && !revealer.is_child_revealed()
                    && let Some(this) = weak.upgrade()
                {
                    let next = this.queue.borrow_mut().finish();
                    if let Some(text) = next {
                        this.present(&text);
                    }
                }
            });
        this
    }

    /// The widget to overlay on the window content.
    pub fn widget(&self) -> &gtk4::Revealer {
        &self.revealer
    }

    pub fn show(self: &Rc<Self>, text: &str) {
        let now = self.queue.borrow_mut().push(text);
        if let Some(text) = now {
            self.present(&text);
        }
    }

    fn present(self: &Rc<Self>, text: &str) {
        self.label.set_label(text);
        self.revealer.set_reveal_child(true);
        self.revealer
            .announce(text, gtk4::AccessibleAnnouncementPriority::Medium);
        self.start_timer();
    }

    fn hide(&self) {
        self.stop_timer();
        self.revealer.set_reveal_child(false);
    }

    fn start_timer(self: &Rc<Self>) {
        self.stop_timer();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(TIMEOUT, move || {
            if let Some(this) = weak.upgrade() {
                // The source is gone once it has fired; forget it instead of removing it.
                this.timeout.take();
                this.hide();
            }
        });
        *self.timeout.borrow_mut() = Some(id);
    }

    fn stop_timer(&self) {
        if let Some(id) = self.timeout.take() {
            id.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_toast_is_shown_at_once() {
        let mut queue = ToastQueue::default();
        assert_eq!(queue.push("Message sent").as_deref(), Some("Message sent"));
    }

    #[test]
    fn later_toasts_wait_and_come_in_order() {
        let mut queue = ToastQueue::default();
        queue.push("Checking for new messages…");
        assert_eq!(queue.push("Message sent"), None);
        assert_eq!(queue.push("Synced 3 contacts"), None);
        assert_eq!(queue.finish().as_deref(), Some("Message sent"));
        assert_eq!(queue.finish().as_deref(), Some("Synced 3 contacts"));
        assert_eq!(queue.finish(), None);
        // Nothing is on screen any more, so the next toast shows right away.
        assert_eq!(queue.push("Message sent").as_deref(), Some("Message sent"));
    }

    #[test]
    fn repeated_toasts_are_not_queued_twice() {
        let mut queue = ToastQueue::default();
        queue.push("Checking for new messages…");
        assert_eq!(queue.push("Checking for new messages…"), None);
        queue.push("Message sent");
        queue.push("Message sent");
        assert_eq!(queue.finish().as_deref(), Some("Message sent"));
        assert_eq!(queue.finish(), None);
    }
}

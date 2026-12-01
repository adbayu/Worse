//! Item bookkeeping of every session the UI shows live: the main chat session plus extra panes (grid widgets).
//! One `View` per session id; a session that is both main and a pane shares one view.

use std::collections::{HashMap, HashSet};

use super::View;

#[derive(Default)]
pub(super) struct Views {
    map: HashMap<String, View>,
    /// Session opened through `OpenSession` / `OpenSessionAll` / create (the chat, find and panels target).
    main: Option<String>,
    /// Sessions opened through `OpenPane`.
    panes: HashSet<String>,
}

impl Views {
    pub(super) fn get(&self, session: &str) -> Option<&View> {
        self.map.get(session)
    }

    pub(super) fn get_mut(&mut self, session: &str) -> Option<&mut View> {
        self.map.get_mut(session)
    }

    pub(super) fn main_id(&self) -> Option<&str> {
        self.main.as_deref()
    }

    pub(super) fn is_main(&self, session: &str) -> bool {
        self.main.as_deref() == Some(session)
    }

    /// Pane sessions that are not also the main session.
    pub(super) fn pane_ids(&self) -> Vec<String> {
        self.panes
            .iter()
            .filter(|id| !self.is_main(id))
            .cloned()
            .collect()
    }

    /// Stores `view` as the main session. Returns the previous main session when its view was dropped (it was
    /// not also open as a pane).
    pub(super) fn insert_main(&mut self, view: View) -> Option<String> {
        let id = view.id.0.clone();
        let previous = self.main.replace(id.clone());
        self.map.insert(id.clone(), view);
        let dropped = previous.filter(|p| *p != id && !self.panes.contains(p))?;
        self.map.remove(&dropped);
        Some(dropped)
    }

    pub(super) fn insert_pane(&mut self, view: View) {
        let id = view.id.0.clone();
        self.panes.insert(id.clone());
        self.map.insert(id, view);
    }

    /// Closes the pane `session`. Returns `true` when its view was dropped (it was a pane and not the main).
    pub(super) fn close_pane(&mut self, session: &str) -> bool {
        if !self.panes.remove(session) || self.is_main(session) {
            return false;
        }
        self.map.remove(session).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{View, Views};
    use harness_core_api as api;

    fn view(id: &str) -> View {
        View::new(api::SessionId::new(id))
    }

    #[test]
    fn opening_a_new_main_drops_the_old_one_unless_it_is_a_pane() {
        let mut views = Views::default();
        assert_eq!(views.insert_main(view("a")), None);
        views.insert_pane(view("b"));
        assert_eq!(views.insert_main(view("c")), Some("a".to_owned()));
        assert!(views.get("a").is_none());
        assert!(views.get("b").is_some());
        // b 同时是 pane：切换主会话时不能丢掉它的视图。
        assert_eq!(views.insert_main(view("b")), Some("c".to_owned()));
        assert_eq!(views.insert_main(view("d")), None);
        assert!(views.get("b").is_some());
        assert_eq!(views.main_id(), Some("d"));
    }

    #[test]
    fn closing_a_pane_keeps_the_main_view() {
        let mut views = Views::default();
        views.insert_main(view("a"));
        views.insert_pane(view("a"));
        views.insert_pane(view("b"));
        assert_eq!(views.pane_ids(), vec!["b".to_owned()]);
        assert!(!views.close_pane("a"));
        assert!(views.get("a").is_some());
        assert!(views.close_pane("b"));
        assert!(views.get("b").is_none());
        assert!(!views.close_pane("b"));
    }
}

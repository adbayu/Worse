//! Chat widgets on the grid: the main chat ("chat", slot 1) shows the open session and is fully interactive;
//! the extra ones ("chat2".."chat4", slots 2-4) are each pinned to a session and show its tail read-only.
//! A slot's colour (`GridUi.slot-color`) marks the widget and the session row it shows.

use super::layout::{self, Cell};

/// Extra chat widgets, in the order they are handed out.
pub(super) const EXTRA: [&str; 3] = ["chat2", "chat3", "chat4"];

/// Slot number of a widget id: 1 the main chat, 2..4 an extra chat, 0 any other widget.
pub(super) fn number(id: &str) -> i32 {
    match id {
        "chat" => 1,
        "chat2" => 2,
        "chat3" => 3,
        "chat4" => 4,
        _ => 0,
    }
}

/// The next extra chat id not on the grid.
pub(super) fn free_slot(cells: &[Cell]) -> Option<&'static str> {
    EXTRA
        .into_iter()
        .find(|id| cells.iter().all(|c| c.id != *id))
}

/// Widget covering grid cell (col, row).
pub(super) fn at(cells: &[Cell], col: i32, row: i32) -> Option<&Cell> {
    cells
        .iter()
        .find(|c| (c.col..c.col + c.w).contains(&col) && (c.row..c.row + c.h).contains(&row))
}

/// Pins `session` to the extra chat `id`, unpinning it from any other extra chat first.
pub(super) fn pin(cells: &mut [Cell], id: &str, session: &str) {
    for cell in cells.iter_mut() {
        if cell.pin == session {
            cell.pin.clear();
        }
    }
    if let Some(cell) = cells.iter_mut().find(|c| c.id == id) {
        session.clone_into(&mut cell.pin);
    }
}

/// The main chat now shows `opened`: an extra chat that had it pinned gets `previous` instead (the two
/// swap places), or nothing. Returns whether a pin changed.
pub(super) fn swap_in(cells: &mut [Cell], opened: &str, previous: Option<&str>) -> bool {
    let Some(cell) = cells.iter_mut().find(|c| c.pin == opened) else {
        return false;
    };
    previous
        .filter(|p| *p != opened)
        .unwrap_or_default()
        .clone_into(&mut cell.pin);
    true
}

/// What a session dropped on the grid at (col, row) does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Drop {
    /// Open it in the main chat.
    Main,
    /// It went into an extra chat (pinned there): ask for its tail.
    Pinned,
    /// Refused; the text is the toast.
    Refused(&'static str),
}

pub(super) const NO_SLOT: &str =
    "Four chat widgets at most: close one or drop on an existing chat.";
pub(super) const IN_MAIN: &str = "That session is already in the main chat.";
const NO_ROOM: &str = "No room there: drop the session on an empty spot or a chat.";

/// A session dropped at (col, row): onto a chat widget, or onto an empty spot (a new chat widget there).
/// Another widget under the pointer refuses the drop (widgets are never split).
pub(super) fn drop_at(
    cells: &mut Vec<Cell>,
    session: &str,
    active: Option<&str>,
    (col, row): (i32, i32),
) -> Drop {
    let target = at(cells, col, row).map(|c| c.id);
    match target.map(number) {
        Some(1) => Drop::Main,
        Some(n) if n > 1 && active == Some(session) => Drop::Refused(IN_MAIN),
        Some(n) if n > 1 => {
            pin(cells, target.unwrap_or_default(), session);
            Drop::Pinned
        }
        _ => {
            // No main chat yet: the first chat placed is the main one.
            let main = cells.iter().all(|c| c.id != "chat");
            let id = if main { Some("chat") } else { free_slot(cells) };
            let Some(id) = id else {
                return Drop::Refused(NO_SLOT);
            };
            if !main && active == Some(session) {
                return Drop::Refused(IN_MAIN);
            }
            if !layout::add_at(cells, id, Some((col, row))) {
                return Drop::Refused(NO_ROOM);
            }
            if main {
                return Drop::Main;
            }
            pin(cells, id, session);
            Drop::Pinned
        }
    }
}

/// "Open in a new chat widget" (Ctrl+click / middle click on a session row).
pub(super) fn open_new(cells: &mut Vec<Cell>, session: &str, active: Option<&str>) -> Drop {
    if cells.iter().all(|c| c.id != "chat") {
        return if layout::add(cells, "chat") {
            Drop::Main
        } else {
            Drop::Refused(NO_ROOM)
        };
    }
    if active == Some(session) {
        return Drop::Refused(IN_MAIN);
    }
    if cells.iter().any(|c| c.pin == session) {
        return Drop::Pinned;
    }
    let Some(id) = free_slot(cells) else {
        return Drop::Refused(NO_SLOT);
    };
    if !layout::add(cells, id) {
        return Drop::Refused(NO_ROOM);
    }
    pin(cells, id, session);
    Drop::Pinned
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Vec<Cell> {
        layout::parse("sessions:0,0,2,12;chat:2,0,4,12;chat2:6,0,4,6@b")
    }

    #[test]
    fn drops_route_by_target() {
        let mut cells = grid();
        assert_eq!(drop_at(&mut cells, "c", Some("a"), (3, 3)), Drop::Main);
        assert_eq!(drop_at(&mut cells, "c", Some("a"), (7, 2)), Drop::Pinned);
        assert_eq!(cells[2].pin, "c");
        assert_eq!(
            drop_at(&mut cells, "a", Some("a"), (7, 2)),
            Drop::Refused(IN_MAIN)
        );
        // Empty spot: a new chat3 there, pinned.
        assert_eq!(drop_at(&mut cells, "d", Some("a"), (8, 9)), Drop::Pinned);
        assert!(cells.iter().any(|c| c.id == "chat3" && c.pin == "d"));
        // On a non-chat widget: refused, nothing is split.
        assert_eq!(
            drop_at(&mut cells, "e", Some("a"), (0, 9)),
            Drop::Refused(NO_ROOM)
        );
        assert!(cells.iter().all(|c| c.id != "chat4"));
        // Moving "d" to chat2 unpins it from chat3.
        pin(&mut cells, "chat2", "d");
        assert_eq!(cells.iter().filter(|c| c.pin == "d").count(), 1);
    }

    #[test]
    fn opening_a_pinned_session_swaps_it_with_the_main_chat() {
        let mut cells = grid();
        assert!(swap_in(&mut cells, "b", Some("a")));
        assert_eq!(cells[2].pin, "a");
        assert!(!swap_in(&mut cells, "z", Some("a")));
        assert_eq!(open_new(&mut cells, "e", Some("b")), Drop::Pinned);
        assert!(cells.iter().any(|c| c.id == "chat3" && c.pin == "e"));
        assert_eq!(number("chat4"), 4);
        assert_eq!(free_slot(&cells), Some("chat4"));
    }
}

//! Pure placement of the widget grid: templates, parsing/saving `appearance.gridLayout`, moves, resizes,
//! adding and closing widgets. Widgets never overlap and always stay inside the 12×12 grid.

pub(super) const COLS: i32 = 12;
pub(super) const ROWS: i32 = 12;

/// (id, title, default width, default height) of every widget, in "Add widget" order.
pub(super) const CATALOG: [(&str, &str, i32, i32); 11] = [
    ("sessions", "Sessions", 2, 12),
    ("chat", "Chat", 4, 12),
    ("files", "Files", 3, 6),
    ("terminal", "Terminal", 6, 4),
    ("git", "Git", 3, 6),
    ("live", "Live", 4, 6),
    ("overview", "Overview", 3, 6),
    ("work", "Work", 4, 6),
    // Extra chat widgets, each pinned to a session (`slots.rs`).
    ("chat2", "Chat", 4, 8),
    ("chat3", "Chat", 4, 8),
    ("chat4", "Chat", 4, 8),
];

/// Arrangements shown as a widget grid; the snap presets start from a template.
pub(super) const GRID_ARRANGEMENTS: [&str; 4] = ["ide", "studio", "code", "grid"];

const DEFAULT: &str = "sessions:0,0,2,12;live:2,0,6,8;terminal:2,8,6,4;chat:8,0,4,12";

fn template(arrangement: &str) -> &'static str {
    match arrangement {
        "ide" => "sessions:0,0,2,12;live:2,0,6,12;chat:8,0,4,12",
        "studio" => "sessions:0,0,2,12;chat:2,0,5,12;live:7,0,5,12",
        "code" => "live:0,0,7,12;chat:7,0,5,12",
        _ => DEFAULT,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cell {
    pub id: &'static str,
    pub col: i32,
    pub row: i32,
    pub w: i32,
    pub h: i32,
    /// Session an extra chat widget shows ("" for the other widgets).
    pub pin: String,
}

impl Cell {
    pub(super) fn overlaps(&self, other: &Cell) -> bool {
        self.col < other.col + other.w
            && other.col < self.col + self.w
            && self.row < other.row + other.h
            && other.row < self.row + self.h
    }

    fn fits(&self) -> bool {
        self.w >= 1
            && self.h >= 1
            && self.col >= 0
            && self.row >= 0
            && self.col + self.w <= COLS
            && self.row + self.h <= ROWS
    }
}

pub(super) fn title(id: &str) -> &'static str {
    CATALOG
        .iter()
        .find(|(i, ..)| *i == id)
        .map_or("", |(_, t, ..)| *t)
}

fn known(id: &str) -> Option<&'static str> {
    CATALOG.iter().find(|(i, ..)| *i == id).map(|(i, ..)| *i)
}

/// Parses `id:col,row,w,h[@session];…`; unknown ids, duplicates, cells outside the grid and overlaps are dropped.
pub(super) fn parse(text: &str) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for part in text.split(';') {
        let Some((id, nums)) = part.trim().split_once(':') else {
            continue;
        };
        // 修复：内置编辑器已删除，旧布局里的 editor 组件改为 Live（同位置）。
        let id = match id.trim() {
            "editor" => "live",
            other => other,
        };
        let Some(id) = known(id) else {
            continue;
        };
        let (nums, pin) = nums.split_once('@').unwrap_or((nums, ""));
        let n: Vec<i32> = nums
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        let [col, row, w, h] = n[..] else {
            continue;
        };
        let pin = pin.trim().to_owned();
        let cell = Cell {
            id,
            col,
            row,
            w,
            h,
            pin,
        };
        if cell.fits() && cells.iter().all(|c| c.id != id && !c.overlaps(&cell)) {
            cells.push(cell);
        }
    }
    cells
}

pub(super) fn serialize(cells: &[Cell]) -> String {
    cells
        .iter()
        .map(|c| {
            let pin = if c.pin.is_empty() {
                String::new()
            } else {
                format!("@{}", c.pin)
            };
            format!("{}:{},{},{},{}{pin}", c.id, c.col, c.row, c.w, c.h)
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// Cells of an arrangement: a preset's template, or the saved grid (default when empty or unreadable).
pub(super) fn for_arrangement(arrangement: &str, saved: &str) -> Vec<Cell> {
    if arrangement == "grid" {
        let cells = parse(saved);
        if !cells.is_empty() {
            return cells;
        }
    }
    parse(template(arrangement))
}

pub(super) fn free(cells: &[Cell], cell: &Cell) -> bool {
    cell.fits() && cells.iter().all(|c| c.id == cell.id || !c.overlaps(cell))
}

/// Moves `id` to (col, row), clamped into the grid. `false` when the spot is taken (nothing changes).
pub(super) fn move_to(cells: &mut [Cell], id: &str, col: i32, row: i32) -> bool {
    let Some(index) = cells.iter().position(|c| c.id == id) else {
        return false;
    };
    let mut cell = cells[index].clone();
    cell.col = col.clamp(0, COLS - cell.w);
    cell.row = row.clamp(0, ROWS - cell.h);
    if !free(cells, &cell) {
        return false;
    }
    cells[index] = cell;
    true
}

/// Resizes `id` to w×h cells at (col, row) (at least 1×1, inside the grid; a left or top edge drag moves the
/// origin too). `false` when it would cover another widget.
pub(super) fn resize(cells: &mut [Cell], id: &str, (col, row): (i32, i32), w: i32, h: i32) -> bool {
    let Some(index) = cells.iter().position(|c| c.id == id) else {
        return false;
    };
    let mut cell = cells[index].clone();
    cell.col = col.clamp(0, COLS - 1);
    cell.row = row.clamp(0, ROWS - 1);
    cell.w = w.clamp(1, COLS - cell.col);
    cell.h = h.clamp(1, ROWS - cell.row);
    // 修复：自动填充（fit）拖动边缘时会挤压/拉伸其它组件，空位永远被填满、放不下新组件；按用户要求撤销。
    if !free(cells, &cell) {
        return false;
    }
    cells[index] = cell;
    true
}

pub(super) fn close(cells: &mut Vec<Cell>, id: &str) {
    cells.retain(|c| c.id != id);
}

/// Adds `id` at the first free spot (top-left first), shrinking it when its default size does not fit,.
/// `false` when the grid has no room left.
pub(super) fn add(cells: &mut Vec<Cell>, id: &str) -> bool {
    add_at(cells, id, None)
}

/// Like `add`, but with `at` the widget must cover that (col, row) cell (a session dropped on the grid).
pub(super) fn add_at(cells: &mut Vec<Cell>, id: &str, at: Option<(i32, i32)>) -> bool {
    let Some(&(id, _, dw, dh)) = CATALOG.iter().find(|(i, ..)| *i == id) else {
        return false;
    };
    if cells.iter().any(|c| c.id == id) {
        return true;
    }
    // Largest area first, so a shrunken widget is as big as the free space allows.
    let mut sizes: Vec<(i32, i32)> = (1..=dw)
        .flat_map(|w| (1..=dh).map(move |h| (w, h)))
        .collect();
    sizes.sort_by_key(|(w, h)| std::cmp::Reverse(w * h));
    for (w, h) in sizes {
        // Top-left corners to try: the whole grid, or the ones whose cell covers `at` (nearest first).
        let spots: Vec<(i32, i32)> = match at {
            None => (0..=ROWS - h)
                .flat_map(|row| (0..=COLS - w).map(move |col| (col, row)))
                .collect(),
            Some((ac, ar)) => (0..h)
                .flat_map(|dr| (0..w).map(move |dc| (ac - dc, ar - dr)))
                .collect(),
        };
        for (col, row) in spots {
            let pin = String::new();
            let cell = Cell {
                id,
                col,
                row,
                w,
                h,
                pin,
            };
            if free(cells, &cell) {
                cells.push(cell);
                return true;
            }
        }
    }
    false
}

/// Catalog widgets not on the grid; of the extra chat widgets only the next free one.
pub(super) fn hidden(cells: &[Cell]) -> Vec<&'static str> {
    let next_chat = super::slots::free_slot(cells);
    CATALOG
        .iter()
        .map(|(id, ..)| *id)
        .filter(|id| cells.iter().all(|c| c.id != *id))
        .filter(|id| super::slots::number(id) < 2 || Some(*id) == next_chat)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_parse_and_round_trip() {
        for arrangement in GRID_ARRANGEMENTS {
            let cells = for_arrangement(arrangement, "");
            assert!(cells.len() >= 2, "{arrangement}");
            assert_eq!(parse(&serialize(&cells)), cells);
        }
        // Junk, unknown ids, overlaps and out-of-grid cells are dropped.
        let cells = parse("chat:0,0,4,12;bogus:1,1,1,1;editor:2,0,4,4;git:10,10,4,4;files:x");
        assert_eq!(cells.len(), 1);
        assert_eq!(for_arrangement("grid", "nonsense"), parse(DEFAULT));
    }

    #[test]
    fn moves_and_resizes_stay_inside_the_grid() {
        let mut cells = parse("sessions:0,0,4,12;chat:8,0,4,12");
        // Half over the chat, centre on empty space: refused.
        assert!(!move_to(&mut cells, "sessions", 5, 0));
        assert_eq!(cells[0].col, 0);
        assert!(move_to(&mut cells, "sessions", 3, 0));
        // Clamped into the grid.
        assert!(move_to(&mut cells, "sessions", -4, 9));
        assert_eq!((cells[0].col, cells[0].row), (0, 0));
        // Over the chat: refused.
        assert!(!resize(&mut cells, "sessions", (0, 0), 12, 12));
        assert!(resize(&mut cells, "sessions", (0, 0), 8, 6));
        assert_eq!((cells[0].w, cells[0].h), (8, 6));
        // A left-edge drag moves the origin and keeps the right edge.
        assert!(resize(&mut cells, "sessions", (2, 0), 6, 6));
        assert_eq!((cells[0].col, cells[0].w), (2, 6));
    }

    #[test]
    fn add_finds_room_and_close_frees_it() {
        let mut cells = for_arrangement("code", "");
        close(&mut cells, "chat");
        // Live is on the grid; of the extra chats only the next one (chat2) is offered.
        assert_eq!(hidden(&cells).len(), CATALOG.len() - 3);
        assert!(add(&mut cells, "files"));
        let files = cells.iter().find(|c| c.id == "files").cloned();
        assert_eq!(files.map(|c| (c.col, c.row, c.w, c.h)), Some((7, 0, 3, 6)));
        assert_eq!(title("files"), "Files");
    }

    #[test]
    fn pinned_chats_round_trip_and_drop_on_a_spot() {
        let mut cells = parse("chat:0,0,4,12;chat2:4,0,4,6@s-1");
        assert_eq!(cells[1].pin, "s-1");
        assert_eq!(parse(&serialize(&cells)), cells);
        // Dropped at (9, 8): the new widget covers that cell.
        assert!(add_at(&mut cells, "chat3", Some((9, 8))));
        let c = cells.iter().find(|c| c.id == "chat3").cloned();
        assert!(c.is_some_and(
            |c| (c.col..c.col + c.w).contains(&9) && (c.row..c.row + c.h).contains(&8)
        ));
    }
}

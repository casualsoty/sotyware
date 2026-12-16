//! The Backpack (ADR-074): a grid of slots showing what the user has
//! collected in sotyware. For now the only item is Coins (ADR-063).
//!
//! The amounts are not the Backpack's: they come from where they are kept
//! ([`Coins`] for Coins), and the Backpack only remembers how the user
//! arranged them: which slot holds how many of which item. Every time it is
//! read, that arrangement is checked against the amounts ([`arrange`]):
//! Coins collected since go into the first slot holding Coins, and Coins
//! that are no longer there (signed in to an account with fewer) leave the
//! last slots first. So the slots always add up to the Coins shown, and
//! signing out and in again brings the same arrangement back.
//!
//! A stack has no maximum. The user moves a whole stack to another slot
//! (swapping with what is there, or merging with the same item) or part of
//! one ([`apply_move`]); nothing is ever deleted. The arrangement is kept
//! on this computer, in `backpack.sqlite3`, and is not synced.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::State;

use crate::cloud::dashboard::{CommandError, ErrorKind};
use crate::coins::{Coins, MAX_COINS};
use crate::features::StoreError;

/// How many slots the Backpack has (8 columns, 5 rows on the page).
pub const SLOTS: usize = 40;
/// The id of the Coins item, as stored.
pub const COINS: &str = "coins";

/// What one slot holds: some amount of one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    pub item: String,
    pub count: u64,
}

/// Every slot, [`SLOTS`] of them, each empty or holding one stack.
pub type Layout = Vec<Option<Stack>>;

/// Where the arrangement is kept (`storage::backpack`).
pub trait BackpackStore: Send {
    /// The stacks as last saved: slot, item id, count.
    fn load(&mut self) -> Result<Vec<(usize, String, u64)>, StoreError>;
    /// Replaces the saved stacks, in one transaction.
    fn save(&mut self, stacks: &[(usize, String, u64)]) -> Result<(), StoreError>;
}

/// The layout saved rows describe: slots outside the grid, empty stacks and
/// a second row for one slot are left out.
pub fn layout_from(rows: Vec<(usize, String, u64)>) -> Layout {
    let mut layout: Layout = vec![None; SLOTS];
    for (slot, item, count) in rows {
        if count == 0 {
            continue;
        }
        if let Some(cell @ None) = layout.get_mut(slot) {
            *cell = Some(Stack {
                item,
                count: count.min(MAX_COINS),
            });
        }
    }
    layout
}

/// The rows that keep `layout`.
pub fn rows_of(layout: &Layout) -> Vec<(usize, String, u64)> {
    layout
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.as_ref().map(|s| (i, s.item.clone(), s.count)))
        .collect()
}

/// How much of `item` the layout holds in all.
pub fn total(layout: &Layout, item: &str) -> u64 {
    layout
        .iter()
        .flatten()
        .filter(|s| s.item == item)
        .fold(0, |sum, s| sum.saturating_add(s.count))
}

/// `stored` made to hold exactly `coins` Coins: what was collected since
/// goes into the first slot holding Coins (else the first empty slot), and
/// what is missing leaves the last slots holding Coins first. Other items
/// are left where they are.
pub fn arrange(stored: Layout, coins: u64) -> Layout {
    let mut layout = stored;
    layout.resize(SLOTS, None);
    let coins = coins.min(MAX_COINS);
    let held = total(&layout, COINS);
    if coins > held {
        let more = coins - held;
        let first = layout
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.item == COINS));
        // With every slot holding something else there is no room to show
        // them.
        if let Some(i) = first.or_else(|| layout.iter().position(Option::is_none)) {
            let stack = layout[i].get_or_insert(Stack {
                item: COINS.to_owned(),
                count: 0,
            });
            stack.count = stack.count.saturating_add(more);
        }
    } else {
        let mut less = held - coins;
        for cell in layout.iter_mut().rev() {
            if less == 0 {
                break;
            }
            if let Some(stack) = cell.as_mut().filter(|s| s.item == COINS) {
                let taken = stack.count.min(less);
                stack.count -= taken;
                less -= taken;
                if stack.count == 0 {
                    *cell = None;
                }
            }
        }
    }
    layout
}

/// Why a move was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveError {
    /// A slot outside the grid.
    NoSuchSlot,
    /// The slot moved from is empty.
    Empty,
    /// Zero, or more than the stack holds.
    BadCount,
    /// Part of a stack onto a slot holding another item.
    Occupied,
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoSuchSlot => "there is no such slot in the backpack",
            Self::Empty => "that slot is empty",
            Self::BadCount => "that many are not in the slot",
            Self::Occupied => "that slot holds something else",
        })
    }
}

/// `layout` after moving `count` (the whole stack if `None`) from slot
/// `from` to slot `to`: onto an empty slot, onto the same item (merged), or,
/// for a whole stack, onto another item (swapped). Moving onto the same
/// slot changes nothing.
pub fn apply_move(
    mut layout: Layout,
    from: usize,
    to: usize,
    count: Option<u64>,
) -> Result<Layout, MoveError> {
    if from >= layout.len() || to >= layout.len() {
        return Err(MoveError::NoSuchSlot);
    }
    let source = layout[from].clone().ok_or(MoveError::Empty)?;
    let n = count.unwrap_or(source.count);
    if n == 0 || n > source.count {
        return Err(MoveError::BadCount);
    }
    if from == to {
        return Ok(layout);
    }
    match layout[to].clone() {
        None => {
            layout[to] = Some(Stack {
                item: source.item.clone(),
                count: n,
            });
        }
        Some(target) if target.item == source.item => {
            layout[to] = Some(Stack {
                item: target.item,
                count: target.count.saturating_add(n),
            });
        }
        Some(target) if n == source.count => {
            layout[to] = Some(source);
            layout[from] = Some(target);
            return Ok(layout);
        }
        Some(_) => return Err(MoveError::Occupied),
    }
    layout[from] = (n < source.count).then(|| Stack {
        item: source.item,
        count: source.count - n,
    });
    Ok(layout)
}

/// What the page shows of one item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemInfo {
    pub name: String,
    pub description: String,
}

/// The item catalogue: what each item is called and what it is.
pub fn item_info(item: &str) -> ItemInfo {
    let (name, description) = match item {
        COINS => (
            "Coins",
            "Collected by clicking the coins that appear on the dashboard now and then. \
             They cannot be spent yet.",
        ),
        // Kept by a newer version of sotyware: shown, never changed.
        _ => ("Unknown item", "Kept by a newer version of sotyware."),
    };
    ItemInfo {
        name: name.to_owned(),
        description: description.to_owned(),
    }
}

/// One slot's stack, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotView {
    pub item: String,
    pub count: u64,
    /// How much of the item the Backpack holds in all slots.
    pub total: u64,
    #[serde(flatten)]
    pub info: ItemInfo,
}

/// The Backpack as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackpackContents {
    /// [`SLOTS`] entries, `null` for an empty slot.
    pub slots: Vec<Option<SlotView>>,
    /// Whether the Coins are the sotyware account's (signed in).
    pub linked: bool,
    /// Why the Coins or the arrangement could not be read, if so: the
    /// slots show what could be read, and nothing can be moved.
    pub storage_error: Option<String>,
}

fn view(layout: &Layout) -> Vec<Option<SlotView>> {
    layout
        .iter()
        .map(|s| {
            s.as_ref().map(|s| SlotView {
                item: s.item.clone(),
                count: s.count,
                total: total(layout, &s.item),
                info: item_info(&s.item),
            })
        })
        .collect()
}

/// The Backpack (managed state).
pub struct Backpack {
    store: Mutex<Result<Box<dyn BackpackStore>, String>>,
    coins: Arc<Coins>,
}

fn storage_error(e: impl std::fmt::Display) -> CommandError {
    CommandError::new(ErrorKind::Storage, e.to_string())
}

impl Backpack {
    pub fn load(store: Result<Box<dyn BackpackStore>, StoreError>, coins: Arc<Coins>) -> Self {
        let store = store.map_err(|e| {
            eprintln!("sotyware: backpack unavailable: {e}");
            e.to_string()
        });
        Self {
            store: Mutex::new(store),
            coins,
        }
    }

    /// The layout as it is now, with the Coins' and the store's errors
    /// (blocking: SQLite). `store` is the locked store.
    fn current(
        &self,
        store: &mut Result<Box<dyn BackpackStore>, String>,
    ) -> (Layout, bool, Option<String>) {
        let status = self.coins.status();
        let (stored, store_error) = match store.as_mut() {
            Ok(s) => match s.load() {
                Ok(rows) => (layout_from(rows), None),
                Err(e) => (layout_from(Vec::new()), Some(e.to_string())),
            },
            Err(e) => (layout_from(Vec::new()), Some(e.clone())),
        };
        let error = status.storage_error.or(store_error);
        (arrange(stored, status.balance), status.linked, error)
    }

    /// What the Backpack holds (blocking: SQLite).
    pub fn contents(&self) -> BackpackContents {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let (layout, linked, storage_error) = self.current(&mut store);
        BackpackContents {
            slots: view(&layout),
            linked,
            storage_error,
        }
    }

    /// Moves `count` (the whole stack if `None`) from slot `from` to slot
    /// `to` and keeps the new arrangement (blocking: SQLite).
    pub fn move_items(
        &self,
        from: usize,
        to: usize,
        count: Option<u64>,
    ) -> Result<BackpackContents, CommandError> {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let (layout, linked, error) = self.current(&mut store);
        if let Some(e) = error {
            return Err(storage_error(format!(
                "the backpack cannot be changed now: {e}"
            )));
        }
        let layout = apply_move(layout, from, to, count)
            .map_err(|e| CommandError::new(ErrorKind::InvalidInput, e.to_string()))?;
        let saved = store
            .as_mut()
            .map_err(|e| e.clone())
            .and_then(|s| s.save(&rows_of(&layout)).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            return Err(storage_error(format!(
                "the backpack could not be saved: {e}"
            )));
        }
        Ok(BackpackContents {
            slots: view(&layout),
            linked,
            storage_error: None,
        })
    }
}

type S<'a> = State<'a, Arc<Backpack>>;

async fn blocking<T: Send + 'static>(
    state: &S<'_>,
    f: impl FnOnce(Arc<Backpack>) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let b = Arc::clone(state);
    tokio::task::spawn_blocking(move || f(b))
        .await
        .unwrap_or_else(|e| {
            Err(CommandError::new(
                ErrorKind::Other,
                format!("the backpack could not be read: {e}"),
            ))
        })
}

/// What the Backpack holds.
#[tauri::command]
pub async fn backpack_contents(state: S<'_>) -> Result<BackpackContents, CommandError> {
    blocking(&state, |b| Ok(b.contents())).await
}

/// Moves a stack, or `count` of it, to another slot.
#[tauri::command]
pub async fn backpack_move(
    state: S<'_>,
    from: usize,
    to: usize,
    count: Option<u64>,
) -> Result<BackpackContents, CommandError> {
    blocking(&state, move |b| b.move_items(from, to, count)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coins(n: u64) -> Option<Stack> {
        Some(Stack {
            item: COINS.to_owned(),
            count: n,
        })
    }

    fn other(n: u64) -> Option<Stack> {
        Some(Stack {
            item: "gem".to_owned(),
            count: n,
        })
    }

    fn with(cells: &[(usize, Option<Stack>)]) -> Layout {
        let mut layout = vec![None; SLOTS];
        for (i, s) in cells {
            layout[*i] = s.clone();
        }
        layout
    }

    #[test]
    fn new_coins_go_into_the_first_coin_slot_or_the_first_empty_one() {
        assert_eq!(arrange(with(&[]), 0), with(&[]));
        assert_eq!(arrange(with(&[]), 30), with(&[(0, coins(30))]));
        assert_eq!(
            arrange(with(&[(0, other(1)), (1, None)]), 30),
            with(&[(0, other(1)), (1, coins(30))])
        );
        assert_eq!(
            arrange(with(&[(5, coins(10)), (2, coins(20))]), 40),
            with(&[(5, coins(10)), (2, coins(30))])
        );
        assert_eq!(arrange(with(&[]), u64::MAX), with(&[(0, coins(MAX_COINS))]));
    }

    #[test]
    fn missing_coins_leave_the_last_coin_slots_first_and_other_items_stay() {
        let stored = with(&[(0, coins(50)), (3, other(2)), (4, coins(20)), (9, coins(5))]);
        assert_eq!(
            arrange(stored.clone(), 60),
            with(&[(0, coins(50)), (3, other(2)), (4, coins(10))])
        );
        assert_eq!(arrange(stored.clone(), 0), with(&[(3, other(2))]));
        // The stored arrangement comes back when the Coins do.
        assert_eq!(arrange(stored.clone(), 75), stored);
    }

    #[test]
    fn a_full_backpack_shows_new_coins_in_a_coin_slot_or_not_at_all() {
        let full = vec![other(1); SLOTS];
        assert_eq!(arrange(full.clone(), 10), full);
        let mut almost = full.clone();
        almost[7] = coins(1);
        let mut after = full;
        after[7] = coins(11);
        assert_eq!(arrange(almost, 11), after);
    }

    #[test]
    fn stored_rows_outside_the_grid_empty_or_doubled_are_left_out() {
        let layout = layout_from(vec![
            (0, COINS.into(), 10),
            (0, COINS.into(), 99),
            (1, COINS.into(), 0),
            (SLOTS, COINS.into(), 5),
            (2, "gem".into(), 3),
        ]);
        assert_eq!(layout, with(&[(0, coins(10)), (2, other(3))]));
        assert_eq!(
            rows_of(&layout),
            vec![(0, COINS.into(), 10), (2, "gem".into(), 3)]
        );
    }

    #[test]
    fn whole_stacks_move_merge_or_swap() {
        let l = with(&[(0, coins(100)), (1, coins(5)), (2, other(3))]);
        assert_eq!(
            apply_move(l.clone(), 0, 10, None),
            Ok(with(&[(10, coins(100)), (1, coins(5)), (2, other(3))]))
        );
        assert_eq!(
            apply_move(l.clone(), 1, 0, None),
            Ok(with(&[(0, coins(105)), (2, other(3))]))
        );
        assert_eq!(
            apply_move(l.clone(), 0, 2, None),
            Ok(with(&[(2, coins(100)), (1, coins(5)), (0, other(3))]))
        );
        assert_eq!(apply_move(l.clone(), 0, 0, None), Ok(l));
    }

    #[test]
    fn part_of_a_stack_goes_to_an_empty_slot_or_the_same_item_only() {
        let l = with(&[(0, coins(100)), (1, coins(5)), (2, other(3))]);
        assert_eq!(
            apply_move(l.clone(), 0, 7, Some(40)),
            Ok(with(&[
                (0, coins(60)),
                (7, coins(40)),
                (1, coins(5)),
                (2, other(3))
            ]))
        );
        assert_eq!(
            apply_move(l.clone(), 0, 1, Some(40)),
            Ok(with(&[(0, coins(60)), (1, coins(45)), (2, other(3))]))
        );
        // All of it, given as a count, is a whole move.
        assert_eq!(
            apply_move(l.clone(), 1, 0, Some(5)),
            Ok(with(&[(0, coins(105)), (2, other(3))]))
        );
        assert_eq!(
            apply_move(l.clone(), 0, 2, Some(40)),
            Err(MoveError::Occupied)
        );
        assert_eq!(
            apply_move(l.clone(), 0, 7, Some(0)),
            Err(MoveError::BadCount)
        );
        assert_eq!(
            apply_move(l.clone(), 0, 7, Some(101)),
            Err(MoveError::BadCount)
        );
        assert_eq!(apply_move(l.clone(), 5, 7, None), Err(MoveError::Empty));
        assert_eq!(
            apply_move(l.clone(), 0, SLOTS, None),
            Err(MoveError::NoSuchSlot)
        );
        assert_eq!(apply_move(l, SLOTS, 0, None), Err(MoveError::NoSuchSlot));
    }

    type Rows = Vec<(usize, String, u64)>;

    /// An arrangement kept in memory, or one that cannot be read.
    struct Memory(Arc<Mutex<Option<Rows>>>);

    impl BackpackStore for Memory {
        fn load(&mut self) -> Result<Vec<(usize, String, u64)>, StoreError> {
            self.0
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| StoreError::new("disk on fire"))
        }

        fn save(&mut self, rows: &[(usize, String, u64)]) -> Result<(), StoreError> {
            let mut kept = self.0.lock().unwrap();
            if kept.is_none() {
                return Err(StoreError::new("disk on fire"));
            }
            *kept = Some(rows.to_vec());
            Ok(())
        }
    }

    fn backpack(rows: Option<Rows>) -> (Backpack, Arc<Coins>) {
        let coins = crate::coins::tests::coins_with_memory();
        let kept = Arc::new(Mutex::new(rows));
        let b = Backpack::load(Ok(Box::new(Memory(kept))), Arc::clone(&coins));
        (b, coins)
    }

    fn counts(c: &BackpackContents) -> Vec<(usize, u64, u64)> {
        c.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| (i, s.count, s.total)))
            .collect()
    }

    #[test]
    fn the_backpack_follows_the_coins_and_keeps_the_users_arrangement() {
        let (b, coins) = backpack(Some(Vec::new()));
        let c = b.contents();
        assert_eq!(c.slots.len(), SLOTS);
        assert_eq!(counts(&c), vec![]);
        assert_eq!(c.storage_error, None);
        coins.start_coins();
        for _ in 0..3 {
            coins.collect_coin_now().unwrap();
        }
        let c = b.contents();
        assert_eq!(counts(&c), vec![(0, 30, 30)]);
        let s = c.slots[0].as_ref().unwrap();
        assert_eq!((s.item.as_str(), s.info.name.as_str()), (COINS, "Coins"));

        let c = b.move_items(0, 12, Some(10)).unwrap();
        assert_eq!(counts(&c), vec![(0, 20, 30), (12, 10, 30)]);
        coins.collect_coin_now().unwrap();
        assert_eq!(counts(&b.contents()), vec![(0, 30, 40), (12, 10, 40)]);
        let c = b.move_items(0, 12, None).unwrap();
        assert_eq!(counts(&c), vec![(12, 40, 40)]);
        assert_eq!(
            b.move_items(0, 1, None).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
    }

    #[test]
    fn an_unreadable_arrangement_is_reported_and_nothing_moves() {
        let (b, coins) = backpack(None);
        coins.start_coins();
        coins.collect_coin_now().unwrap();
        let c = b.contents();
        assert_eq!(counts(&c), vec![(0, 10, 10)]);
        assert!(c.storage_error.is_some());
        assert_eq!(
            b.move_items(0, 1, None).unwrap_err().kind,
            ErrorKind::Storage
        );
    }
}

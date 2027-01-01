// SPDX-License-Identifier: GPL-3.0-or-later
//! The strokes of a layer, as a node has them.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use anyhow::{Context, Result};
use orrastra_scene::{Map, Name, Value};
use orrastra_strokes::Stroke;

use crate::laid::{CHANNELS, Laid};
use crate::old::{self, Path};

/// All strokes of a layer, the first laid first. A copy costs nothing.
#[derive(Clone)]
pub struct Strokes {
    all: Arc<[Arc<Laid>]>,
    /// For each what it hangs on, as the layer has it. Whoever knows shapes can read it. Empty when none does.
    on: Arc<[Option<Value>]>,
}

/// By the text of a stroke, where that lies in memory, and the detail.
type Known = HashMap<(usize, u64), (Name, Weak<Laid>)>;

/// By the sum of a text, and the detail.
type Made = HashMap<([u8; 32], u64), Weak<[Arc<Laid>]>>;

/// The strokes that layers have now: one more stroke makes none of the others anew.
static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);

impl Strokes {
    /// From a map with a text for each, in the order they were laid, or the one text that the old app had for all. `detail`: 1 is as
    /// fine as each brush needs, 2 twice as fine. `on` has what they hang on, by the same names.
    pub fn read(value: &Value, on: &Value, detail: f64) -> Result<Strokes> {
        let Some(all) = value.map() else {
            let Some(text) = value.text() else {
                return Ok(Strokes::of([].into()));
            };
            return Strokes::made(text, detail, || old::strokes(text));
        };
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() > 1000 + 2 * all.len() {
            known.retain(|_, (_, laid)| laid.strong_count() > 0);
        }
        let one = |(id, text): (&Name, &Value)| {
            let Value::Text(text) = text else {
                anyhow::bail!("The stroke {id} is damaged")
            };
            let (_, held) = known
                .entry((text.as_ptr().addr(), detail.to_bits()))
                .or_insert_with(|| (text.clone(), Weak::new()));
            if let Some(laid) = held.upgrade() {
                return Ok(laid);
            }
            let value = Value::read(text).ok();
            let value = value.as_ref().and_then(Value::map);
            let stroke = Stroke::read(value.with_context(|| format!("The stroke {id} is damaged"))?)?;
            let laid = Arc::new(Laid::new(&stroke, detail)?);
            *held = Arc::downgrade(&laid);
            Ok(laid)
        };
        let laid = Strokes::of(all.iter().map(one).collect::<Result<_>>()?);
        let on = match on.map().filter(|on| on.iter().next().is_some()) {
            None => laid.on.clone(),
            Some(on) => {
                let on: HashMap<&Name, &Value> = on.iter().collect();
                all.iter().map(|(id, _)| on.get(id).copied().cloned()).collect()
            }
        };
        Ok(Strokes { on, ..laid })
    }

    fn of(all: Arc<[Arc<Laid>]>) -> Strokes {
        Strokes {
            all,
            on: Arc::default(),
        }
    }

    /// What a path lays.
    pub fn along(path: &Path, more: &Map, detail: f64) -> Result<Strokes> {
        let told = format!("{path:?} {}", Value::Map(more.clone()).write_short());
        Strokes::made(&told, detail, || Ok(vec![path.stroke(more)?]))
    }

    /// `told` is all that they come of: as long as somebody has the same, these are the very same strokes, so what was laid of them counts.
    fn made(told: &str, detail: f64, strokes: impl FnOnce() -> Result<Vec<Stroke>>) -> Result<Strokes> {
        static MADE: LazyLock<Mutex<Made>> = LazyLock::new(Mutex::default);
        let made = || MADE.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (*blake3::hash(told.as_bytes()).as_bytes(), detail.to_bits());
        if let Some(all) = made().get(&key).and_then(Weak::upgrade) {
            return Ok(Strokes::of(all));
        }
        let all = strokes()?
            .iter()
            .map(|stroke| Laid::new(stroke, detail).map(Arc::new))
            .collect::<Result<Arc<[_]>>>()?;
        let mut made = made();
        made.retain(|_, all| all.strong_count() > 0);
        made.insert(key, Arc::downgrade(&all));
        Ok(Strokes::of(all))
    }

    pub fn all(&self) -> &[Arc<Laid>] {
        &self.all
    }

    /// What one of them hangs on, as the layer has it.
    pub fn on(&self, stroke: usize) -> Option<&Value> {
        self.on.get(stroke)?.as_ref()
    }

    /// What they paint: places in [`CHANNELS`].
    pub fn channels(&self) -> Vec<usize> {
        let paints = |c: &usize| self.all.iter().any(|s| !s.erases && s.paints.iter().any(|p| p.0 == *c));
        (0..CHANNELS.len()).filter(paints).collect()
    }

    /// How many of them are the same in both, each in its place.
    pub fn shared(&self, o: &Strokes) -> usize {
        let both = self.all.iter().zip(&*o.all);
        both.filter(|(a, b)| Arc::ptr_eq(a, b)).count()
    }

    /// Whether they are the very same strokes, and not others that do the same.
    pub fn is(&self, other: &Strokes) -> bool {
        // a list that is the same one in memory is soon told
        let on = |a: &Option<Value>, b: &Option<Value>| match (a, b) {
            (Some(Value::List(a)), Some(Value::List(b))) => Arc::ptr_eq(a, b) || a == b,
            (a, b) => a == b,
        };
        self.all.len() == other.all.len()
            && self.all.iter().zip(other.all.iter()).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.on.len() == other.on.len()
            && self.on.iter().zip(other.on.iter()).all(|(a, b)| on(a, b))
    }
}

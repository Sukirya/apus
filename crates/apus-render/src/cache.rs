use std::collections::HashMap;
use std::hash::Hash;

struct Slot<V> {
    value: V,
    weight: usize,
    used: u64,
}

pub(crate) struct LruCache<K, V> {
    map: HashMap<K, Slot<V>>,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
    tick: u64,
}

impl<K: Eq + Hash + Clone, V> LruCache<K, V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { map: HashMap::new(), max_entries: max_entries.max(1), max_bytes, bytes: 0, tick: 0 }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    pub fn get(&mut self, key: &K) -> Option<&V> {
        let tick = self.next_tick();
        let slot = self.map.get_mut(key)?;
        slot.used = tick;
        Some(&slot.value)
    }

    pub fn insert(&mut self, key: K, value: V, weight: usize) {
        let tick = self.next_tick();
        if weight > self.max_bytes {
            self.remove(&key);
            return;
        }
        let old_weight = match self.map.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let slot = e.get_mut();
                let old = slot.weight;
                slot.value = value;
                slot.weight = weight;
                slot.used = tick;
                old
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Slot { value, weight, used: tick });
                0
            }
        };
        self.bytes = self.bytes.saturating_sub(old_weight).saturating_add(weight);
        while self.map.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some(old_key) = self.map.iter().min_by_key(|(_, s)| s.used).map(|(k, _)| k.clone()) else { break };
            self.remove(&old_key);
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some(old) = self.map.remove(key) {
            self.bytes = self.bytes.saturating_sub(old.weight);
        }
    }
}

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::Arc;

pub(crate) struct BoundedCache<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    cap: usize,
}

impl<K: Eq + Hash + Clone, V> BoundedCache<K, V> {
    pub fn new(cap: usize) -> Self {
        Self { map: HashMap::new(), order: VecDeque::new(), cap: cap.max(1) }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    pub fn insert(&mut self, key: K, value: V) {
        if let Some(slot) = self.map.get_mut(&key) {
            *slot = value;
            return;
        }
        while self.map.len() >= self.cap {
            let Some(old) = self.order.pop_front() else { break };
            self.map.remove(&old);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }
}

pub(crate) struct BucketCache<B, V> {
    buckets: HashMap<B, HashMap<Arc<str>, V>>,
    order: VecDeque<(B, Arc<str>)>,
    len: usize,
    cap: usize,
}

impl<B: Copy + Eq + Hash, V> BucketCache<B, V> {
    pub fn new(cap: usize) -> Self {
        Self { buckets: HashMap::new(), order: VecDeque::new(), len: 0, cap: cap.max(1) }
    }

    pub fn get(&self, bucket: &B, key: &str) -> Option<&V> {
        self.buckets.get(bucket).and_then(|bucket| bucket.get(key))
    }

    pub fn insert(&mut self, bucket: B, key: Arc<str>, value: V) {
        if let Some(existing) = self.buckets.get_mut(&bucket) {
            if let Some(slot) = existing.get_mut(&*key) {
                *slot = value;
                return;
            }
        }
        while self.len >= self.cap {
            let Some((old_bucket, old_key)) = self.order.pop_front() else { break };
            let mut empty = false;
            if let Some(entries) = self.buckets.get_mut(&old_bucket) {
                if entries.remove(&*old_key).is_some() {
                    self.len -= 1;
                    empty = entries.is_empty();
                }
            }
            if empty {
                self.buckets.remove(&old_bucket);
            }
        }
        self.order.push_back((bucket, Arc::clone(&key)));
        self.buckets.entry(bucket).or_default().insert(key, value);
        self.len += 1;
    }
}

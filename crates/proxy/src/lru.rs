use std::{
    collections::{BTreeMap, HashMap},
    hash::Hash,
};

/// Keeps values up to a total size. When it is full, those go first that nobody has asked
/// for the longest.
pub struct Lru<K, V> {
    items: HashMap<K, Item<V>>,
    /// Keys by their last use.
    order: BTreeMap<u64, K>,
    uses: u64,
    size: usize,
    most: usize,
}

struct Item<V> {
    value: V,
    size: usize,
    used: u64,
}

impl<K: Clone + Eq + Hash, V> Lru<K, V> {
    pub fn new(most: usize) -> Self {
        Self {
            items: HashMap::new(),
            order: BTreeMap::new(),
            uses: 0,
            size: 0,
            most,
        }
    }

    pub fn get(&mut self, key: &K) -> Option<&V> {
        let item = self.items.get_mut(key)?;
        self.uses += 1;
        if let Some(key) = self.order.remove(&item.used) {
            self.order.insert(self.uses, key);
        }
        item.used = self.uses;
        Some(&item.value)
    }

    pub fn insert(&mut self, key: K, value: V, size: usize) {
        self.remove(&key);
        self.uses += 1;
        let used = self.uses;
        self.order.insert(used, key.clone());
        self.items.insert(key, Item { value, size, used });
        self.size += size;
        while self.size > self.most {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            self.remove(&oldest);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.most);
    }

    fn remove(&mut self, key: &K) {
        if let Some(item) = self.items.remove(key) {
            self.order.remove(&item.used);
            self.size -= item.size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_asks_for_makes_room() {
        let mut lru = Lru::new(30);
        for key in ["a", "b", "c"] {
            lru.insert(key, key, 10);
        }
        assert_eq!(lru.get(&"a"), Some(&"a"));
        lru.insert("d", "d", 10);
        assert_eq!(lru.get(&"b"), None);
        assert!(["a", "c", "d"].iter().all(|key| lru.get(key).is_some()));

        lru.insert("a", "new", 25);
        assert_eq!(lru.get(&"a"), Some(&"new"));
        assert_eq!((lru.items.len(), lru.order.len(), lru.size), (1, 1, 25));
        lru.insert("too large", "", 31);
        assert_eq!((lru.items.len(), lru.order.len(), lru.size), (0, 0, 0));
    }
}

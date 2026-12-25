//! A growing signal that forgets its old end but keeps counting from the start.

#[derive(Debug, Clone)]
pub struct History<T> {
    items: Vec<T>,
    first: usize,
}

impl<T: Copy> History<T> {
    pub fn new() -> Self {
        Self { items: Vec::new(), first: 0 }
    }

    pub fn first(&self) -> usize {
        self.first
    }

    pub fn end(&self) -> usize {
        self.first + self.items.len()
    }

    pub fn push(&mut self, item: T) {
        self.items.push(item);
    }

    pub fn extend(&mut self, items: &[T]) {
        self.items.extend_from_slice(items);
    }

    pub fn get(&self, index: usize) -> Option<T> {
        self.items.get(index.checked_sub(self.first)?).copied()
    }

    /// What is still remembered of `from..to`.
    pub fn slice(&self, from: usize, to: usize) -> &[T] {
        let to = to.clamp(self.first, self.end());
        let from = from.clamp(self.first, to);
        &self.items[from - self.first..to - self.first]
    }

    /// Allow everything before `index` to be forgotten. Moves memory only now and then.
    pub fn forget_before(&mut self, index: usize) {
        let n = index.min(self.end()).saturating_sub(self.first);
        if n > self.items.len() / 2 {
            self.items.drain(..n);
            self.first += n;
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.first = 0;
    }
}

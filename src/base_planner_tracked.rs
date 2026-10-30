//! Shared plan collections: snapshots are cheap; only an edited collection is copied.
use serde::{Deserialize, Serialize};
use std::{
    ops::{Deref, DerefMut},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
static NEXT: AtomicU64 = AtomicU64::new(1);
fn version() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}
#[derive(Debug)]
pub(super) struct Tracked<T> {
    value: Arc<T>,
    version: u64,
}
impl<T> Tracked<T> {
    pub(super) fn version(&self) -> u64 {
        self.version
    }
}
impl<T> From<T> for Tracked<T> {
    fn from(value: T) -> Self {
        Self {
            value: Arc::new(value),
            version: version(),
        }
    }
}
impl<T: Default> Default for Tracked<T> {
    fn default() -> Self {
        T::default().into()
    }
}
impl<T> Clone for Tracked<T> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            version: self.version,
        }
    }
}
impl<T> Deref for Tracked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: Clone> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.version = version();
        Arc::make_mut(&mut self.value)
    }
}
impl<T: PartialEq> PartialEq for Tracked<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.value, &other.value) || *self.value == *other.value
    }
}
impl<T: Eq> Eq for Tracked<T> {}
impl<T: Serialize> Serialize for Tracked<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(s)
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Tracked<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        T::deserialize(d).map(Into::into)
    }
}
impl<'a, T> IntoIterator for &'a Tracked<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.value.as_ref().into_iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut Tracked<T>
where
    &'a mut T: IntoIterator,
{
    type Item = <&'a mut T as IntoIterator>::Item;
    type IntoIter = <&'a mut T as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.deref_mut().into_iter()
    }
}
impl<T: Clone + IntoIterator> IntoIterator for Tracked<T> {
    type Item = T::Item;
    type IntoIter = T::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.value).into_iter()
    }
}
impl<A, T: FromIterator<A>> FromIterator<A> for Tracked<T> {
    fn from_iter<I: IntoIterator<Item = A>>(iter: I) -> Self {
        T::from_iter(iter).into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshots_share_storage_until_mutated_and_keep_the_json_shape() {
        let mut current: Tracked<Vec<u64>> = vec![1, 2].into();
        let before = current.clone();
        assert!(Arc::ptr_eq(&before.value, &current.value));
        assert_eq!(before.version(), current.version());
        current.push(3);
        assert_ne!(before.version(), current.version());
        assert_eq!(&*before, &[1, 2]);
        assert_eq!(serde_json::to_string(&current).unwrap(), "[1,2,3]");
    }
}

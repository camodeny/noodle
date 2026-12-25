//! Entities and components.
//!
//! Each component type lives in its own tightly packed array, with a sparse index from entity to slot.
//! A query walks the smallest array involved and looks the rest up, so cost follows what matches.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Fast hasher for keys that are already well mixed or small integers.
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);
impl Hasher for FxHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entity {
    pub index: u32,
    pub generation: u32,
}

const NONE: u32 = u32::MAX;

pub struct Pool<T> {
    sparse: Vec<u32>,
    entities: Vec<Entity>,
    data: Vec<T>,
}

impl<T> Pool<T> {
    #[inline]
    fn slot(&self, index: u32) -> Option<usize> {
        match self.sparse.get(index as usize) {
            Some(&s) if s != NONE => Some(s as usize),
            _ => None,
        }
    }
}

trait AnyPool {
    fn remove(&mut self, index: u32);
    fn any(&self) -> &dyn Any;
    fn any_mut(&mut self) -> &mut dyn Any;
}
impl<T: 'static> AnyPool for Pool<T> {
    fn remove(&mut self, index: u32) {
        let Some(slot) = self.slot(index) else { return };
        self.sparse[index as usize] = NONE;
        self.data.swap_remove(slot);
        self.entities.swap_remove(slot);
        if let Some(moved) = self.entities.get(slot) {
            self.sparse[moved.index as usize] = slot as u32;
        }
    }
    fn any(&self) -> &dyn Any {
        self
    }
    fn any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct World {
    generations: Vec<u32>,
    alive: Vec<bool>,
    free: Vec<u32>,
    pools: FxMap<TypeId, Box<dyn AnyPool>>,
}

impl World {
    /// Create an entity from a tuple of components: `world.spawn((Transform::default(), Spin(2.0)))`.
    pub fn spawn(&mut self, bundle: impl Bundle) -> Entity {
        let index = self.free.pop().unwrap_or_else(|| {
            self.generations.push(0);
            self.alive.push(false);
            self.generations.len() as u32 - 1
        });
        self.alive[index as usize] = true;
        let e = Entity { index, generation: self.generations[index as usize] };
        bundle.insert(self, e);
        e
    }
    pub fn contains(&self, e: Entity) -> bool {
        self.generations.get(e.index as usize) == Some(&e.generation) && self.alive[e.index as usize]
    }
    pub fn despawn(&mut self, e: Entity) {
        if !self.contains(e) {
            return;
        }
        for pool in self.pools.values_mut() {
            pool.remove(e.index);
        }
        self.alive[e.index as usize] = false;
        self.generations[e.index as usize] += 1;
        self.free.push(e.index);
    }
    fn pool<T: 'static>(&self) -> Option<&Pool<T>> {
        self.pools.get(&TypeId::of::<T>())?.any().downcast_ref()
    }
    fn pool_mut<T: 'static>(&mut self) -> &mut Pool<T> {
        self.pools
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(Pool::<T> { sparse: Vec::new(), entities: Vec::new(), data: Vec::new() }))
            .any_mut()
            .downcast_mut()
            .unwrap()
    }
    /// Add or replace a component. Does nothing if the entity is gone.
    pub fn insert<T: 'static>(&mut self, e: Entity, value: T) {
        if !self.contains(e) {
            return;
        }
        let pool = self.pool_mut::<T>();
        if let Some(slot) = pool.slot(e.index) {
            pool.data[slot] = value;
            return;
        }
        if pool.sparse.len() <= e.index as usize {
            pool.sparse.resize(e.index as usize + 1, NONE);
        }
        pool.sparse[e.index as usize] = pool.data.len() as u32;
        pool.data.push(value);
        pool.entities.push(e);
    }
    pub fn remove<T: 'static>(&mut self, e: Entity) {
        if self.contains(e) {
            self.pool_mut::<T>().remove(e.index);
        }
    }
    pub fn get<T: 'static>(&self, e: Entity) -> Option<&T> {
        if !self.contains(e) {
            return None;
        }
        let pool = self.pool::<T>()?;
        pool.slot(e.index).map(|s| &pool.data[s])
    }
    pub fn get_mut<T: 'static>(&mut self, e: Entity) -> Option<&mut T> {
        if !self.contains(e) {
            return None;
        }
        let pool = self.pool_mut::<T>();
        pool.slot(e.index).map(|s| &mut pool.data[s])
    }
    pub fn has<T: 'static>(&self, e: Entity) -> bool {
        self.get::<T>(e).is_some()
    }
    /// Iterate entities that have every listed component:
    /// `for (e, (t, spin)) in world.query::<(&mut Transform, &Spin)>() { .. }`
    pub fn query<Q: Query>(&mut self) -> QueryIter<'_, Q> {
        let mut types = Vec::with_capacity(4);
        Q::types(&mut types);
        for (i, t) in types.iter().enumerate() {
            assert!(!types[..i].contains(t), "a query can't name the same component twice");
        }
        let (state, entities) = Q::prepare(self);
        QueryIter { state, entities, i: 0, _world: std::marker::PhantomData }
    }
}

/// One `&T` or `&mut T` in a query.
pub trait Fetch {
    type Component: 'static;
    type Item<'a>;
    /// # Safety
    /// `ptr` must point at a live component that nothing else borrows for `'a`.
    unsafe fn fetch<'a>(ptr: *mut Self::Component) -> Self::Item<'a>;
}
impl<T: 'static> Fetch for &T {
    type Component = T;
    type Item<'a> = &'a T;
    unsafe fn fetch<'a>(ptr: *mut T) -> &'a T {
        unsafe { &*ptr }
    }
}
impl<T: 'static> Fetch for &mut T {
    type Component = T;
    type Item<'a> = &'a mut T;
    unsafe fn fetch<'a>(ptr: *mut T) -> &'a mut T {
        unsafe { &mut *ptr }
    }
}

/// Raw view of one pool, valid while the query borrows the world mutably.
pub struct RawPool<T> {
    sparse: *const u32,
    sparse_len: usize,
    data: *mut T,
}
impl<T> RawPool<T> {
    #[inline]
    fn find(&self, index: u32) -> Option<*mut T> {
        if index as usize >= self.sparse_len {
            return None;
        }
        // SAFETY: bounds checked above; slots always index into `data`.
        unsafe {
            let s = *self.sparse.add(index as usize);
            if s == NONE { None } else { Some(self.data.add(s as usize)) }
        }
    }
}

pub trait Query {
    type State;
    type Item<'a>;
    fn types(out: &mut Vec<TypeId>);
    fn prepare(world: &mut World) -> (Self::State, (*const Entity, usize));
    fn get<'a>(state: &Self::State, index: u32) -> Option<Self::Item<'a>>;
}

macro_rules! impl_query {
    ($($f:ident $i:tt),+) => {
        impl<$($f: Fetch),+> Query for ($($f,)+) {
            type State = ($(RawPool<$f::Component>,)+);
            type Item<'a> = ($($f::Item<'a>,)+);
            fn types(out: &mut Vec<TypeId>) { $(out.push(TypeId::of::<$f::Component>());)+ }
            fn prepare(world: &mut World) -> (Self::State, (*const Entity, usize)) {
                let mut best: (*const Entity, usize) = (std::ptr::null(), usize::MAX);
                let state = ($({
                    let p = world.pool_mut::<$f::Component>();
                    if p.entities.len() < best.1 { best = (p.entities.as_ptr(), p.entities.len()); }
                    RawPool { sparse: p.sparse.as_ptr(), sparse_len: p.sparse.len(), data: p.data.as_mut_ptr() }
                },)+);
                (state, best)
            }
            #[inline]
            fn get<'a>(state: &Self::State, index: u32) -> Option<Self::Item<'a>> {
                // SAFETY: component types are distinct (checked in `query`) and each entity is visited once.
                Some(($(unsafe { $f::fetch(state.$i.find(index)?) },)+))
            }
        }
    };
}
impl_query!(A 0);
impl_query!(A 0, B 1);
impl_query!(A 0, B 1, C 2);
impl_query!(A 0, B 1, C 2, D 3);
impl_query!(A 0, B 1, C 2, D 3, E 4);

pub struct QueryIter<'w, Q: Query> {
    state: Q::State,
    entities: (*const Entity, usize),
    i: usize,
    _world: std::marker::PhantomData<&'w mut World>,
}
impl<'w, Q: Query> Iterator for QueryIter<'w, Q> {
    type Item = (Entity, Q::Item<'w>);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        while self.i < self.entities.1 {
            // SAFETY: in bounds, and the world can't change while we hold its borrow.
            let e = unsafe { *self.entities.0.add(self.i) };
            self.i += 1;
            if let Some(item) = Q::get(&self.state, e.index) {
                return Some((e, item));
            }
        }
        None
    }
}

/// A tuple of components to spawn together.
pub trait Bundle {
    fn insert(self, world: &mut World, e: Entity);
}
macro_rules! impl_bundle {
    ($($t:ident $i:tt),*) => {
        impl<$($t: 'static),*> Bundle for ($($t,)*) {
            #[allow(unused_variables)]
            fn insert(self, world: &mut World, e: Entity) { $(world.insert(e, self.$i);)* }
        }
    };
}
impl_bundle!();
impl_bundle!(A 0);
impl_bundle!(A 0, B 1);
impl_bundle!(A 0, B 1, C 2);
impl_bundle!(A 0, B 1, C 2, D 3);
impl_bundle!(A 0, B 1, C 2, D 3, E 4);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_query_despawn() {
        let mut w = World::default();
        let a = w.spawn((1i32, 2.0f32));
        let b = w.spawn((10i32,));
        let c = w.spawn((100i32, 5.0f32));
        for (_, (i, f)) in w.query::<(&mut i32, &f32)>() {
            *i += *f as i32;
        }
        assert_eq!((w.get(a), w.get(b), w.get(c)), (Some(&3), Some(&10), Some(&105)));
        w.despawn(a);
        assert_eq!(w.get::<i32>(a), None);
        assert_eq!(w.get(c), Some(&5.0f32));
        let d = w.spawn((7i32,));
        assert_eq!(d.index, a.index);
        assert!(!w.contains(a) && w.contains(d));
        w.remove::<f32>(c);
        assert_eq!(w.query::<(&f32,)>().count(), 0);
        assert_eq!(w.query::<(&i32,)>().count(), 3);
    }

    #[test]
    #[should_panic]
    fn aliasing_query_panics() {
        World::default().query::<(&mut i32, &i32)>();
    }
}

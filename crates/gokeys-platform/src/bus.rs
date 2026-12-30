//! The event channel the settings UI subscribes to.
//!
//! The daemon is the single writer: it publishes [`Event`]s as its state
//! changes, and every subscriber (menu bar, settings window) gets its own
//! receiver. A dropped subscriber is pruned on the next publish, so a closed
//! window cannot leak senders or make the daemon grow.
//!
//! No OS types and no async runtime: a plain `std::sync::mpsc` fan-out, which
//! keeps this crate usable from the UI, the daemon and tests alike.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::Event;

/// Keep the last events for a UI that subscribes after the fact.
const HISTORY: usize = 32;

#[derive(Debug, Default)]
struct BusInner {
    subscribers: Vec<Sender<Event>>,
    latest: Option<Event>,
    history: Vec<Event>,
}

/// A cloneable publish/subscribe channel of [`Event`]s.
#[derive(Clone, Debug, Default)]
pub struct EventBus {
    inner: Arc<Mutex<BusInner>>,
}

/// One subscriber's end of an [`EventBus`].
#[derive(Debug)]
pub struct Subscription {
    receiver: Receiver<Event>,
}

impl Subscription {
    /// Block until the next event arrives, or until the bus is dropped.
    pub fn recv(&self) -> Option<Event> {
        self.receiver.recv().ok()
    }

    /// Take the next event if one is queued.
    pub fn try_recv(&self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }
}

impl EventBus {
    /// An empty bus.
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribe. Events published after this call are delivered; the events
    /// in [`EventBus::history`] let a late subscriber draw the current state.
    pub fn subscribe(&self) -> Subscription {
        let (sender, receiver) = mpsc::channel();
        self.lock().subscribers.push(sender);
        Subscription { receiver }
    }

    /// Publish one event to every live subscriber.
    pub fn publish(&self, event: Event) {
        let mut inner = self.lock();
        inner.latest = Some(event.clone());
        inner.history.push(event.clone());
        if inner.history.len() > HISTORY {
            inner.history.remove(0);
        }
        inner
            .subscribers
            .retain(|sender| sender.send(event.clone()).is_ok());
    }

    /// The most recent event, for a UI that is opening now.
    pub fn latest(&self) -> Option<Event> {
        self.lock().latest.clone()
    }

    /// The bounded recent history, oldest first.
    pub fn history(&self) -> Vec<Event> {
        self.lock().history.clone()
    }

    /// Number of live subscribers.
    pub fn subscriber_count(&self) -> usize {
        self.lock().subscribers.len()
    }

    fn lock(&self) -> MutexGuard<'_, BusInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Health, Language};

    #[test]
    fn a_subscriber_receives_published_events() {
        let bus = EventBus::new();
        let subscription = bus.subscribe();

        bus.publish(Event::LanguageChanged(Language::English));
        assert_eq!(
            subscription.try_recv(),
            Some(Event::LanguageChanged(Language::English))
        );
        assert_eq!(subscription.try_recv(), None);
        assert_eq!(
            bus.latest(),
            Some(Event::LanguageChanged(Language::English))
        );
    }

    #[test]
    fn every_subscriber_gets_its_own_copy() {
        let bus = EventBus::new();
        let first = bus.subscribe();
        let second = bus.subscribe();

        bus.publish(Event::HealthChanged(Health::Healthy));
        assert_eq!(
            first.try_recv(),
            Some(Event::HealthChanged(Health::Healthy))
        );
        assert_eq!(
            second.try_recv(),
            Some(Event::HealthChanged(Health::Healthy))
        );
    }

    #[test]
    fn a_dropped_subscriber_is_pruned_instead_of_leaking() {
        let bus = EventBus::new();
        let subscription = bus.subscribe();
        assert_eq!(bus.subscriber_count(), 1);

        drop(subscription);
        bus.publish(Event::Shutdown);
        assert_eq!(bus.subscriber_count(), 0);
    }

    #[test]
    fn history_is_bounded_and_ordered() {
        let bus = EventBus::new();
        for _ in 0..(HISTORY + 5) {
            bus.publish(Event::Shutdown);
        }
        assert_eq!(bus.history().len(), HISTORY);
        assert_eq!(bus.latest(), Some(Event::Shutdown));
    }
}

//! What came of the orders of the last minutes, by the id a client gave them.
//!
//! A client that lost the answer to an order (a reload, a dropped connection) sends the same order
//! again and must get the same task, not a second agent. The Management API has no such ids, so
//! [`TaskOrchestratorActor`](super::TaskOrchestratorActor) keeps them, in memory only: a restart of
//! the server forgets them.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::task_orchestrator_actor::CreateTaskError;
use crate::services::management_api_client::TaskResponse;

/// How long an order is remembered. The client repeats one for ten minutes
/// (`client/src/features/bots/startOrder.ts`), so this has to be longer.
pub const REMEMBERED_FOR: Duration = Duration::from_secs(15 * 60);
/// Of one person, whose oldest order goes for a new one.
const MOST_OF_ONE: usize = 32;
/// Of everybody together.
const MOST: usize = 1024;

/// The answer to an order; `None` while it is out.
pub type Answer = Option<Result<TaskResponse, CreateTaskError>>;

/// Whose order it is and the id they gave it. An id alone finds nothing: with another person's id
/// one gets a task of one's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrderKey {
    pub by: String,
    pub id: String,
}

struct Order {
    at: Instant,
    agent: String,
    task: String,
    answer: watch::Receiver<Answer>,
}

/// What is known of an order that comes in.
pub enum Known {
    /// It was given before; this is or will be its answer.
    Repeat(watch::Receiver<Answer>),
    /// The id was used for something else.
    Another,
    /// It is new, and remembered from now on. Its answer goes in here.
    New(watch::Sender<Answer>),
}

#[derive(Default)]
pub struct TaskOrders(HashMap<OrderKey, Order>);

impl TaskOrders {
    pub fn take(&mut self, key: &OrderKey, agent: &str, task: &str, now: Instant) -> Known {
        self.0
            .retain(|_, order| now.duration_since(order.at) < REMEMBERED_FOR);
        if let Some(order) = self.0.get(key) {
            return match order.agent == agent && order.task == task {
                true => Known::Repeat(order.answer.clone()),
                false => Known::Another,
            };
        }
        if self.0.keys().filter(|k| k.by == key.by).count() >= MOST_OF_ONE {
            self.drop_oldest(|k| k.by == key.by);
        }
        if self.0.len() >= MOST {
            self.drop_oldest(|_| true);
        }
        let (tell, answer) = watch::channel(None);
        let order = Order {
            at: now,
            agent: agent.to_string(),
            task: task.to_string(),
            answer,
        };
        self.0.insert(key.clone(), order);
        Known::New(tell)
    }

    /// Nothing was started for it, so the same order may be tried anew.
    pub fn forget(&mut self, key: &OrderKey) {
        self.0.remove(key);
    }

    fn drop_oldest(&mut self, of: impl Fn(&OrderKey) -> bool) {
        let mine = self.0.iter().filter(|(key, _)| of(key));
        let oldest = mine.min_by_key(|(_, order)| order.at);
        if let Some(key) = oldest.map(|(key, _)| key.clone()) {
            self.0.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(by: &str, id: usize) -> OrderKey {
        OrderKey {
            by: by.into(),
            id: id.to_string(),
        }
    }

    fn is_new(orders: &mut TaskOrders, key: &OrderKey, now: Instant) -> bool {
        matches!(orders.take(key, "a", "t", now), Known::New(_))
    }

    #[test]
    fn an_order_is_remembered_for_some_minutes_from_when_it_was_given() {
        let (mut orders, start) = (TaskOrders::default(), Instant::now());
        assert!(is_new(&mut orders, &key("anne", 1), start));
        // Asking again does not make it younger.
        let late = start + REMEMBERED_FOR - Duration::from_secs(1);
        assert!(!is_new(&mut orders, &key("anne", 1), late));
        assert!(is_new(&mut orders, &key("anne", 1), start + REMEMBERED_FOR));
    }

    #[test]
    fn a_new_order_takes_the_place_of_the_persons_own_oldest() {
        let (mut orders, start) = (TaskOrders::default(), Instant::now());
        let at = |n: usize| start + Duration::from_millis(n as u64);
        assert!(is_new(&mut orders, &key("ben", 0), start));
        for n in 0..=MOST_OF_ONE {
            assert!(is_new(&mut orders, &key("anne", n), at(n + 1)));
        }
        let now = at(100);
        assert!(!is_new(&mut orders, &key("ben", 0), now));
        assert!(!is_new(&mut orders, &key("anne", 1), now));
        assert!(!is_new(&mut orders, &key("anne", MOST_OF_ONE), now));
        assert!(is_new(&mut orders, &key("anne", 0), now));
    }

    #[test]
    fn there_is_a_most_for_everybody_together() {
        let (mut orders, start) = (TaskOrders::default(), Instant::now());
        for n in 0..MOST + 5 {
            let by = format!("person {n}");
            let now = start + Duration::from_millis(n as u64);
            assert!(is_new(&mut orders, &key(&by, 1), now));
        }
        assert_eq!(orders.0.len(), MOST);
        assert!(!orders.0.contains_key(&key("person 4", 1)));
        assert!(orders.0.contains_key(&key("person 5", 1)));
    }
}

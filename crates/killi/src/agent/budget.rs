use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::llm::Usage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BudgetLimits {
    pub time: Option<Duration>,
    pub tokens: Option<u64>,
    pub requests: Option<u32>,
    pub subagents: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetExhausted {
    Time,
    Tokens,
    Requests,
    Subagents,
}

impl fmt::Display for BudgetExhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Self::Time => "time",
            Self::Tokens => "token",
            Self::Requests => "request",
            Self::Subagents => "subagent",
        };
        write!(f, "the shared turn {kind} budget is exhausted")
    }
}

impl std::error::Error for BudgetExhausted {}

#[derive(Clone)]
pub struct Budget(Rc<RefCell<State>>);

struct State {
    limits: BudgetLimits,
    started: Instant,
    tokens: u64,
    requests: u32,
    subagents: usize,
}

impl Budget {
    pub fn new(limits: BudgetLimits) -> Self {
        Self(Rc::new(RefCell::new(State {
            limits,
            started: Instant::now(),
            tokens: 0,
            requests: 0,
            subagents: 0,
        })))
    }

    pub fn admit_request(&self) -> Result<(), BudgetExhausted> {
        let mut state = self.0.borrow_mut();
        check_work(&state)?;
        state.requests = state.requests.saturating_add(1);
        Ok(())
    }

    pub fn settle(&self, usage: &Usage) {
        let mut state = self.0.borrow_mut();
        state.tokens = state
            .tokens
            .saturating_add(usage.prompt.saturating_add(usage.completion));
    }

    pub fn admit_subagent(&self) -> Result<(), BudgetExhausted> {
        self.admit_subagents(1)
    }

    pub fn admit_subagents(&self, count: usize) -> Result<(), BudgetExhausted> {
        let mut state = self.0.borrow_mut();
        check_work(&state)?;
        if let Some(limit) = state.limits.subagents {
            let used = state.subagents;
            if used > limit || count > limit - used {
                return Err(BudgetExhausted::Subagents);
            }
        }
        state.subagents = state.subagents.saturating_add(count);
        Ok(())
    }

    pub fn deadline(&self) -> Option<Instant> {
        let state = self.0.borrow();
        state
            .limits
            .time
            .and_then(|limit| state.started.checked_add(limit))
    }

    pub fn remaining(&self) -> Option<Duration> {
        self.deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    pub fn exhausted(&self) -> Option<BudgetExhausted> {
        check_work(&self.0.borrow()).err()
    }
}

fn check_work(state: &State) -> Result<(), BudgetExhausted> {
    if state
        .limits
        .time
        .is_some_and(|limit| state.started.elapsed() >= limit)
    {
        return Err(BudgetExhausted::Time);
    }
    if state
        .limits
        .tokens
        .is_some_and(|limit| state.tokens >= limit)
    {
        return Err(BudgetExhausted::Tokens);
    }
    if state
        .limits
        .requests
        .is_some_and(|limit| state.requests >= limit)
    {
        return Err(BudgetExhausted::Requests);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(prompt: u64, completion: u64) -> Usage {
        Usage {
            prompt,
            completion,
            ..Usage::default()
        }
    }

    #[test]
    fn the_default_has_no_limits() {
        let budget = Budget::new(BudgetLimits::default());
        for _ in 0..100 {
            budget.admit_request().unwrap();
            budget.admit_subagent().unwrap();
        }
        budget.settle(&usage(u64::MAX - 10, 20));
        assert_eq!(budget.exhausted(), None);
        assert_eq!(budget.deadline(), None);
        assert_eq!(budget.remaining(), None);
        assert_eq!(budget.0.borrow().tokens, u64::MAX);
    }

    #[test]
    fn clones_share_requests_and_settled_tokens() {
        let budget = Budget::new(BudgetLimits {
            requests: Some(3),
            tokens: Some(25),
            ..BudgetLimits::default()
        });
        let child = budget.clone();
        budget.admit_request().unwrap();
        child.admit_request().unwrap();
        budget.settle(&usage(10, 5));
        child.settle(&usage(7, 3));
        assert_eq!(budget.0.borrow().requests, 2);
        assert_eq!(budget.0.borrow().tokens, 25);
        assert_eq!(budget.exhausted(), Some(BudgetExhausted::Tokens));
        assert_eq!(
            child.admit_request(),
            Err(BudgetExhausted::Tokens),
            "token exhaustion wins before another request is counted"
        );
        assert_eq!(budget.0.borrow().requests, 2);
    }

    #[test]
    fn a_failed_provider_attempt_still_spends_its_admitted_request() {
        let budget = Budget::new(BudgetLimits {
            requests: Some(2),
            ..BudgetLimits::default()
        });
        budget.admit_request().unwrap();
        budget.admit_request().unwrap();
        assert_eq!(budget.exhausted(), Some(BudgetExhausted::Requests));
        assert_eq!(
            budget.admit_request(),
            Err(BudgetExhausted::Requests),
            "there is no refund path for a request whose provider call failed"
        );
        assert_eq!(budget.0.borrow().requests, 2);
    }

    #[test]
    fn token_settlement_counts_prompt_plus_completion_only() {
        let budget = Budget::new(BudgetLimits {
            tokens: Some(15),
            ..BudgetLimits::default()
        });
        budget.settle(&Usage {
            prompt: 8,
            cached: 8,
            completion: 7,
            reasoning: 7,
            cache_reported: true,
        });
        assert_eq!(budget.0.borrow().tokens, 15);
        assert_eq!(budget.admit_request(), Err(BudgetExhausted::Tokens));
        assert_eq!(budget.admit_subagent(), Err(BudgetExhausted::Tokens));
    }

    #[test]
    fn swarm_admission_is_atomic_and_does_not_block_its_own_members() {
        let budget = Budget::new(BudgetLimits {
            requests: Some(1),
            subagents: Some(2),
            ..BudgetLimits::default()
        });
        assert_eq!(budget.admit_subagents(3), Err(BudgetExhausted::Subagents));
        assert_eq!(budget.0.borrow().subagents, 0);
        budget.admit_subagents(2).unwrap();
        assert_eq!(budget.0.borrow().subagents, 2);
        assert_eq!(budget.exhausted(), None);
        budget.admit_request().unwrap();
        assert_eq!(
            budget.admit_subagent(),
            Err(BudgetExhausted::Requests),
            "work exhaustion is reported before the subagent cap"
        );
    }

    #[test]
    fn an_exact_subagent_cap_does_not_end_the_turn() {
        let budget = Budget::new(BudgetLimits {
            subagents: Some(1),
            ..BudgetLimits::default()
        });
        budget.admit_subagent().unwrap();
        assert_eq!(budget.exhausted(), None);
        budget.admit_request().unwrap();
        assert_eq!(budget.admit_subagent(), Err(BudgetExhausted::Subagents));
        assert_eq!(budget.0.borrow().subagents, 1);
    }

    #[test]
    fn time_has_a_deadline_and_stops_all_new_work() {
        let budget = Budget::new(BudgetLimits {
            time: Some(Duration::from_secs(30)),
            ..BudgetLimits::default()
        });
        assert!(budget.deadline().is_some());
        assert!(budget.remaining().unwrap() <= Duration::from_secs(30));
        budget.0.borrow_mut().started = Instant::now() - Duration::from_secs(31);
        assert_eq!(budget.remaining(), Some(Duration::ZERO));
        assert_eq!(budget.exhausted(), Some(BudgetExhausted::Time));
        assert_eq!(budget.admit_request(), Err(BudgetExhausted::Time));
        assert_eq!(budget.admit_subagents(4), Err(BudgetExhausted::Time));
        assert_eq!(budget.0.borrow().requests, 0);
        assert_eq!(budget.0.borrow().subagents, 0);
    }

    #[test]
    fn zero_limits_are_already_spent() {
        let requests = Budget::new(BudgetLimits {
            requests: Some(0),
            ..BudgetLimits::default()
        });
        assert_eq!(requests.admit_request(), Err(BudgetExhausted::Requests));
        let subagents = Budget::new(BudgetLimits {
            subagents: Some(0),
            ..BudgetLimits::default()
        });
        assert_eq!(subagents.admit_subagent(), Err(BudgetExhausted::Subagents));
        assert_eq!(subagents.exhausted(), None);
    }

    #[test]
    fn exhaustion_is_copyable_and_displayable() {
        let reason = BudgetExhausted::Tokens;
        let copied = reason;
        assert_eq!(reason, copied);
        assert_eq!(
            reason.to_string(),
            "the shared turn token budget is exhausted"
        );
    }
}

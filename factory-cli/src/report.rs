use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pass,
    Fail,
    Blocked,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Blocked => "BLOCKED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    state: State,
    name: &'static str,
    detail: String,
    required: bool,
}

impl Check {
    pub fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(State::Pass, name, detail)
    }

    pub fn fail(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(State::Fail, name, detail)
    }

    pub fn blocked(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(State::Blocked, name, detail)
    }

    pub fn informational(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn is_informational(&self) -> bool {
        !self.required
    }

    pub fn is_required_failure(&self) -> bool {
        self.required && self.state != State::Pass
    }

    pub fn print(&self) {
        println!("{:<7} {}: {}", self.state.label(), self.name, self.detail);
    }

    pub fn line(&self) -> String {
        format!("{:<7} {}: {}", self.state.label(), self.name, self.detail)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "state": self.state.label(),
            "name": self.name,
            "detail": self.detail,
            "required": self.required,
        })
    }

    fn new(state: State, name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            state,
            name,
            detail: detail.into(),
            required: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, State};

    #[test]
    fn informational_checks_do_not_block() {
        let check = Check::fail("Core health [informational]", "not running").informational();
        assert!(!check.is_required_failure());
        assert!(check.is_informational());
        assert_eq!(check.state(), State::Fail);
        assert_eq!(check.to_json()["required"], false);
    }

    #[test]
    fn required_failures_and_blocked_checks_block() {
        assert!(Check::fail("A", "x").is_required_failure());
        assert!(Check::blocked("B", "x").is_required_failure());
        assert!(!Check::pass("C", "x").is_required_failure());
    }
}

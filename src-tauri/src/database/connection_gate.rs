use rusqlite::Connection;
use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Debug, Clone, Copy)]
struct GateState {
    generation: u64,
    restoring: bool,
}

struct SharedInner {
    connection: Mutex<Connection>,
    state: Mutex<GateState>,
}

/// A clone captures the database generation at the time the request is created.
/// Requests captured before or during a restore cannot access the restored DB.
pub struct SharedConnection {
    inner: Arc<SharedInner>,
    generation: u64,
}

impl SharedConnection {
    pub fn new(connection: Connection) -> Self {
        Self {
            inner: Arc::new(SharedInner {
                connection: Mutex::new(connection),
                state: Mutex::new(GateState {
                    generation: 0,
                    restoring: false,
                }),
            }),
            generation: 0,
        }
    }

    /// Lock the connection only if this request's generation remains current.
    /// The state lock is deliberately released before waiting on the connection;
    /// the second check closes the race with a restore reserved while waiting.
    pub fn lock(&self) -> Result<MutexGuard<'_, Connection>, ConnectionGateError> {
        self.check_current()?;
        let connection = self
            .inner
            .connection
            .lock()
            .map_err(|_| ConnectionGateError::ConnectionPoisoned)?;
        self.check_current()?;
        Ok(connection)
    }

    pub fn begin_restore(&self) -> Result<RestoreGuard, ConnectionGateError> {
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| ConnectionGateError::GatePoisoned)?;
        if state.restoring {
            return Err(ConnectionGateError::RestoreInProgress);
        }
        if state.generation != self.generation {
            return Err(ConnectionGateError::StaleRequest);
        }
        let reserved_generation = state
            .generation
            .checked_add(1)
            .ok_or(ConnectionGateError::GenerationExhausted)?;
        let release_generation = reserved_generation
            .checked_add(1)
            .ok_or(ConnectionGateError::GenerationExhausted)?;
        state.generation = reserved_generation;
        state.restoring = true;
        Ok(RestoreGuard {
            inner: Arc::clone(&self.inner),
            release_generation,
        })
    }

    fn check_current(&self) -> Result<(), ConnectionGateError> {
        let state = self
            .inner
            .state
            .lock()
            .map_err(|_| ConnectionGateError::GatePoisoned)?;
        if state.restoring {
            return Err(ConnectionGateError::RestoreInProgress);
        }
        if state.generation != self.generation {
            return Err(ConnectionGateError::StaleRequest);
        }
        Ok(())
    }
}

impl Clone for SharedConnection {
    fn clone(&self) -> Self {
        // Clone is used when a command is dispatched. Capture the current
        // generation even if the source handle is stale, so a fresh dispatch
        // after restore completion becomes usable.
        let generation = self
            .inner
            .state
            .lock()
            .map(|state| state.generation)
            .unwrap_or(u64::MAX);
        Self {
            inner: Arc::clone(&self.inner),
            generation,
        }
    }
}

/// Exclusive reservation for restore. Its connection lock intentionally bypasses
/// the request gate because all ordinary requests are rejected during this guard.
pub struct RestoreGuard {
    inner: Arc<SharedInner>,
    release_generation: u64,
}

impl RestoreGuard {
    pub fn lock_connection(&self) -> Result<MutexGuard<'_, Connection>, ConnectionGateError> {
        self.inner
            .connection
            .lock()
            .map_err(|_| ConnectionGateError::ConnectionPoisoned)
    }
}

impl Drop for RestoreGuard {
    fn drop(&mut self) {
        // Recover poisoned gate state so an aborted/panicked restore cannot leave
        // the application permanently marked as restoring.
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.generation = self.release_generation;
        state.restoring = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionGateError {
    RestoreInProgress,
    StaleRequest,
    GatePoisoned,
    ConnectionPoisoned,
    GenerationExhausted,
}

impl fmt::Display for ConnectionGateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RestoreInProgress => "Database restore is in progress. Retry after it completes.",
            Self::StaleRequest => "The database changed during this request. Reload and retry.",
            Self::GatePoisoned => "Database access is unavailable because its state is locked.",
            Self::ConnectionPoisoned => {
                "Database access is unavailable because its connection is locked."
            }
            Self::GenerationExhausted => "Database generation counter is exhausted.",
        })
    }
}

impl std::error::Error for ConnectionGateError {}

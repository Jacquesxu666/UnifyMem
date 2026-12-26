use crate::GIB;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BudgetError {
    #[error("reserve_os_bytes ({reserve}) must be less than total_bytes ({total})")]
    ReserveExceedsTotal { reserve: u64, total: u64 },
    #[error("pressure thresholds must satisfy 0.0 < soft ({soft}) < critical ({critical}) <= 1.0")]
    InvalidThresholds { soft: f32, critical: f32 },
}

/// Memory budget policy for Apple Silicon unified memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryBudget {
    pub total_bytes: u64,
    pub reserve_os_bytes: u64,
    pub max_model_pool_bytes: u64,
    pub soft_pressure_threshold: f32,
    pub critical_pressure_threshold: f32,
    pub auto_evict: bool,
}

impl MemoryBudget {
    pub fn new(total_bytes: u64, reserve_os_gb: f64) -> Self {
        let reserve_os_bytes = ((reserve_os_gb.max(0.0)) * (GIB as f64)) as u64;
        let clamped_reserve = reserve_os_bytes.min(total_bytes);
        let max_model_pool_bytes = total_bytes.saturating_sub(clamped_reserve);
        Self {
            total_bytes,
            reserve_os_bytes: clamped_reserve,
            max_model_pool_bytes,
            soft_pressure_threshold: 0.78,
            critical_pressure_threshold: 0.90,
            auto_evict: true,
        }
    }

    pub fn effective_model_limit_bytes(&self) -> u64 {
        let pool_by_reserve = self.total_bytes.saturating_sub(self.reserve_os_bytes);
        pool_by_reserve.min(self.max_model_pool_bytes)
    }

    pub fn available_for_models_bytes(&self, used_os_bytes: u64) -> u64 {
        let limit = self.effective_model_limit_bytes();
        limit.saturating_sub(used_os_bytes)
    }

    pub fn validate(&self) -> Result<(), BudgetError> {
        if self.total_bytes > 0 && self.reserve_os_bytes >= self.total_bytes {
            return Err(BudgetError::ReserveExceedsTotal {
                reserve: self.reserve_os_bytes,
                total: self.total_bytes,
            });
        }
        if !(0.0 < self.soft_pressure_threshold
            && self.soft_pressure_threshold < self.critical_pressure_threshold
            && self.critical_pressure_threshold <= 1.0)
        {
            return Err(BudgetError::InvalidThresholds {
                soft: self.soft_pressure_threshold,
                critical: self.critical_pressure_threshold,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_calculates_model_pool() {
        let budget = MemoryBudget::new(128 * GIB, 24.0);
        assert_eq!(budget.reserve_os_bytes, 24 * GIB);
        assert_eq!(budget.max_model_pool_bytes, 104 * GIB);
        assert_eq!(budget.effective_model_limit_bytes(), 104 * GIB);
        assert!(budget.validate().is_ok());
    }

    #[test]
    fn budget_rejects_invalid_thresholds() {
        let mut budget = MemoryBudget::new(64 * GIB, 16.0);
        budget.soft_pressure_threshold = 0.95;
        budget.critical_pressure_threshold = 0.90;
        assert!(budget.validate().is_err());
    }
}

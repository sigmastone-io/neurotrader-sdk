// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Ai,
    Stochastic,
    TechnicalAnalysis,
    EventDriven,
    Fundamental,
    VolatilityBased,
    SimpleBaseline,
    Test,
}

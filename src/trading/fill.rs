use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use neurotrader_market_data::AssetId;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Fill {
    /// Price at which this portion of the order was executed.
    pub price: f64,

    /// Quantity executed (base asset).
    pub quantity: f64,

    /// Fee paid for this fill (in fee_asset).
    pub fee: f64,

    /// Asset in which the fee is denominated (UUID).
    pub fee_asset: AssetId,

    /// When the fill occurred
    pub timestamp: DateTime<Utc>,
}

impl Fill {
    /// What this fill moved in the quote asset, before the fee: the notional value of the trade.
    pub fn notional(&self) -> f64 {
        self.price * self.quantity
    }
}

#![no_std]
//! Bounded online estimator primitives. Outputs are advisory, never authority.
use alphex_upup::Observation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Authority { AdvisoryOnly }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forecast { pub value: f32, pub confidence: f32, pub authority: Authority }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnlineLinearModel { weights: [f32; 4], observations: u64 }

impl Default for OnlineLinearModel {
    fn default() -> Self { Self { weights: [0.0; 4], observations: 0 } }
}
impl OnlineLinearModel {
    pub const fn observations(&self) -> u64 { self.observations }
    pub fn predict(&self, features: [f32; 4]) -> Forecast {
        let mut value = 0.0;
        let mut i = 0;
        while i < 4 { value += self.weights[i] * features[i]; i += 1; }
        Forecast {
            value: if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 },
            confidence: (self.observations as f32 / 1000.0).clamp(0.0, 0.95),
            authority: Authority::AdvisoryOnly,
        }
    }
    pub fn observe(&mut self, features: [f32; 4], target: f32, rate: f32) -> bool {
        if !target.is_finite() || !(0.0..=0.05).contains(&rate)
            || features.iter().any(|v| !v.is_finite()) { return false; }
        let error = target.clamp(0.0, 1.0) - self.predict(features).value;
        let mut i = 0;
        while i < 4 {
            self.weights[i] = (self.weights[i] + rate * error * features[i]).clamp(-4.0, 4.0);
            i += 1;
        }
        self.observations = self.observations.saturating_add(1);
        true
    }
}

pub fn cpu_feature(value: Observation<u16>) -> Option<f32> {
    match value {
        Observation::Value(permille) if permille <= 1000 => Some(permille as f32 / 1000.0),
        Observation::Value(_) | Observation::Unknown(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alphex_upup::UnknownReason;
    #[test]
    fn prediction_is_bounded_and_advisory() {
        let mut model = OnlineLinearModel::default();
        assert!(model.observe([1.0, 0.0, 0.0, 0.0], 0.8, 0.01));
        let result = model.predict([1.0, 0.0, 0.0, 0.0]);
        assert_eq!(result.authority, Authority::AdvisoryOnly);
        assert!((0.0..=1.0).contains(&result.value));
    }
    #[test]
    fn invalid_samples_are_rejected() {
        let mut model = OnlineLinearModel::default();
        assert!(!model.observe([f32::NAN, 0.0, 0.0, 0.0], 0.5, 0.01));
        assert!(!model.observe([0.0; 4], 0.5, 0.2));
        assert_eq!(model.observations(), 0);
    }
    #[test]
    fn unknown_hardware_data_does_not_become_zero() {
        assert_eq!(cpu_feature(Observation::Unknown(UnknownReason::NotExposed)), None);
        assert_eq!(cpu_feature(Observation::Value(500)), Some(0.5));
        assert_eq!(cpu_feature(Observation::Value(1001)), None);
    }
}

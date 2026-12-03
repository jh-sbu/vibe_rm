//! Whether to flee (`plans/combat-ai.md` step 3d): the threat-ratio rule
//! `ai::threat` documents, decided in the fighter's own step from the
//! check its blackboard carries when one falls due. The ratio and the
//! strengths it sums stay in `ai::threat`, which also ends a flee once the
//! fighter has been safe long enough.
//!
//! Fleeing isn't scored against the other actions: while it lasts it
//! replaces them (but for a swing already under way, which ends first),
//! as it did before; cornered with the threat close, it fights.

use super::Blackboard;
use crate::ai::ActorRuntime;

impl ActorRuntime {
    /// Count down to its next flee check; with one due on its blackboard,
    /// flee if hurt (cowards: whatever) and its side's threat ratio is
    /// below its confidence (with the fight's modifier), or, fleeing, stop
    /// once the ratio is back at or above it.
    pub(in crate::ai) fn flee_decision(&mut self, dt: f32, board: &Blackboard) {
        let hurt = self.exec.health < self.stats.max_health || self.stats.confidence == 0;
        let threshold = self.stats.confidence_value;
        let Some(c) = self.exec.combat.as_mut() else {
            return;
        };
        c.threat_check -= dt;
        let Some(check) = board.threat else {
            return;
        };
        c.threat_check = check.every;
        c.recheck = false;
        let threshold = threshold + c.confidence_mod;
        let ratio = check.ratio;
        log::debug!(
            "{}: threat ratio {ratio:.3} against {threshold:.3}{}{}",
            self.ref_id,
            if hurt { "" } else { " (unhurt)" },
            if c.fleeing { ", fleeing" } else { "" }
        );
        if !c.fleeing && hurt && ratio < threshold {
            c.fleeing = true;
            c.flee_distance = check.flee_distance;
            c.safe = 0.0;
            if !c.swinging() {
                c.attack = None;
                c.draw = Default::default();
            }
            self.set_guard(0.0);
            log::info!(
                "{} flees (threat ratio {ratio:.3} < {threshold:.3}; health {:.0} / {:.0})",
                self.ref_id,
                self.exec.health,
                self.stats.max_health
            );
        } else if c.fleeing && ratio >= threshold {
            c.fleeing = false;
            c.away_to = None;
            log::info!(
                "{} stops fleeing (threat ratio {ratio:.3} >= {threshold:.3})",
                self.ref_id
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::combat::{Combat, CombatStats, ThreatCheck};
    use esp::FormId;
    use glam::Mat4;
    use std::sync::Arc;

    fn fighter(health: f32) -> ActorRuntime {
        let mut a = ActorRuntime::new(
            FormId(1),
            FormId(2),
            Arc::new(crate::world::skeleton::Skeleton::default()),
            Mat4::IDENTITY,
            Vec::new(),
            0.0,
        );
        a.stats = Arc::new(CombatStats {
            max_health: 100.0,
            confidence: 2,
            confidence_value: 0.15,
            ..(*a.stats).clone()
        });
        a.exec.health = health;
        a.exec.combat = Some(Combat::new(FormId(3)));
        a
    }

    fn due(ratio: f32) -> Blackboard {
        Blackboard {
            threat: Some(ThreatCheck {
                ratio,
                every: 5.0,
                flee_distance: 2048.0,
            }),
            ..Default::default()
        }
    }

    fn fleeing(a: &ActorRuntime) -> bool {
        a.exec.combat.as_ref().unwrap().fleeing
    }

    #[test]
    fn only_the_hurt_flee_and_only_when_a_check_is_due() {
        let mut a = fighter(100.0);
        a.flee_decision(0.1, &due(0.1));
        assert!(!fleeing(&a), "unhurt");
        let mut a = fighter(90.0);
        a.flee_decision(0.1, &Blackboard::default());
        assert!(!fleeing(&a), "no check due");
        a.flee_decision(0.1, &due(0.1));
        assert!(fleeing(&a));
        let c = a.exec.combat.as_ref().unwrap();
        assert_eq!(c.flee_distance, 2048.0);
        assert_eq!(c.threat_check, 5.0);
    }

    #[test]
    fn a_fleeing_fighter_turns_back_once_the_ratio_recovers() {
        let mut a = fighter(50.0);
        a.flee_decision(0.1, &due(0.1));
        assert!(fleeing(&a));
        a.flee_decision(0.1, &due(0.12));
        assert!(fleeing(&a));
        a.flee_decision(0.1, &due(0.2));
        assert!(!fleeing(&a));
        assert!(a.exec.combat.as_ref().unwrap().away_to.is_none());
    }

    #[test]
    fn the_fights_modifier_raises_the_line() {
        // 0.15 + 0.5: fled at 0.6, not at 0.7.
        let mut a = fighter(90.0);
        a.exec.combat.as_mut().unwrap().confidence_mod = 0.5;
        a.flee_decision(0.1, &due(0.7));
        assert!(!fleeing(&a));
        a.flee_decision(0.1, &due(0.6));
        assert!(fleeing(&a));
    }
}

use crate::Channel;

/// The amplifier styles the model reproduces.
///
/// The user-facing names are descriptive; the reference circuits are noted on each variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Archetype {
    /// Reference: Vox AC30 Top Boost. EL84s without global feedback, top-boost tone stack.
    BritishChime,
    /// Reference: Fender Twin Reverb (blackface). 6L6s with feedback, Fender FMV tone stack.
    #[default]
    AmericanClean,
    /// Reference: Marshall Plexi (1959 Super Lead). Cascaded triodes, EL34s, Marshall FMV stack.
    BritishCrunch,
    /// Reference: Marshall JCM800 2203. The Plexi's preamp plus a cold-clipper stage, master
    /// volume, EL34s: tighter and more compressed.
    BritishLead,
    /// Reference: Trainwreck Express (country rock to classic rock). The tone stack right after
    /// the first triode, so Treble also sets how hard the next two stages are driven; EL34s
    /// with a master.
    BoutiqueCrunch,
    /// Reference: Peavey 5150 (1992), lead channel, from the factory drawing. Five 12AX7 stages in
    /// cascade (the third a cold clipper), a unity buffer into the tone stack, one more after the
    /// Post Gain.
    ModernHighGain,
    /// Reference: Soldano SLO-100, overdrive channel. Four 12AX7 stages (the third a cold
    /// clipper with a 39k cathode), a cathode follower into a Marshall-like stack, a master
    /// before the phase inverter, four 6L6s with heavy feedback.
    AmericanLead,
    /// Reference: Friedman Small Box, channel 2. A hot-rodded Marshall: three 12AX7 stages, the
    /// second biased cold but fully bypassed, a cathode follower into the Marshall stack, a
    /// master, two EL34s.
    BoutiqueLead,
    /// Reference: Mesa/Boogie Mark IIC+, lead channel. The tone stack right after the first
    /// triode, as on a Fender, then two gain pots (Volume 1 and Lead Drive) and four more stages
    /// with no cathode follower; its own five-band equalizer before four 6L6s.
    CaliforniaLead,
    /// Reference: Mesa/Boogie Dual Rectifier Rev F, red channel. The Soldano's cascade with a 39k
    /// cold clipper, a Presence that shunts the tone stack's output, and four 6L6s with their
    /// feedback switched out (Modern) or in (Vintage).
    RectifiedLead,
    /// Reference: Bogner Ecstasy 101B, blue channel, with the red and clean ones. A Marshall-like
    /// cascade of three 12AX7 stages (four on red) with much of the gain thrown away between
    /// them, a cathode follower into the Marshall stack, four EL34s on a high supply.
    BavarianLead,
}

impl Archetype {
    pub const ALL: [Archetype; 11] = [
        Archetype::BritishChime,
        Archetype::AmericanClean,
        Archetype::BritishCrunch,
        Archetype::BritishLead,
        Archetype::BoutiqueCrunch,
        Archetype::ModernHighGain,
        Archetype::AmericanLead,
        Archetype::BoutiqueLead,
        Archetype::CaliforniaLead,
        Archetype::RectifiedLead,
        Archetype::BavarianLead,
    ];

    /// The channels it has ([`crate::Controls::channel`]), its main one first.
    pub fn channels(self) -> &'static [Channel] {
        match self {
            Archetype::ModernHighGain | Archetype::AmericanLead | Archetype::RectifiedLead => {
                &[Channel::Main, Channel::Second, Channel::SecondClean]
            }
            Archetype::BavarianLead => &[Channel::Main, Channel::Second, Channel::Third],
            Archetype::BritishChime
            | Archetype::BritishCrunch
            | Archetype::BoutiqueLead
            | Archetype::CaliforniaLead => &[Channel::Main, Channel::Second],
            Archetype::AmericanClean | Archetype::BritishLead | Archetype::BoutiqueCrunch => {
                &[Channel::Main]
            }
        }
    }

    /// The channel a panel's switches pick: its second one's, else its third one's where it has
    /// one ([`Archetype::channels`]).
    pub fn channel(self, second: bool, clean: bool, third: bool) -> Channel {
        let has = |c| self.channels().contains(&c);
        if second && has(Channel::Second) {
            Channel::from_switches(true, clean)
        } else if third && has(Channel::Third) {
            Channel::Third
        } else {
            Channel::Main
        }
    }

    /// Name shown to the musician.
    pub fn display_name(self) -> &'static str {
        match self {
            Archetype::BritishChime => "Top Boost 30",
            Archetype::AmericanClean => "Blackface Twin",
            Archetype::BritishCrunch => "Plexi 59",
            Archetype::BritishLead => "Brit 800",
            Archetype::BoutiqueCrunch => "Wreck Express",
            Archetype::ModernHighGain => "Lead 6160",
            Archetype::AmericanLead => "Solo 100",
            Archetype::BoutiqueLead => "Little Box",
            Archetype::CaliforniaLead => "Landmark 2C+",
            Archetype::RectifiedLead => "Double Recto",
            Archetype::BavarianLead => "Euphoria 101",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        for (i, a) in Archetype::ALL.iter().enumerate() {
            for b in &Archetype::ALL[i + 1..] {
                assert_ne!(a.display_name(), b.display_name());
            }
        }
    }
}

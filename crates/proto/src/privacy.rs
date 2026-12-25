//! Who may see what. Every decoded item carries a [`Visibility`], and the
//! server must call [`Visibility::allows`] before sending it anywhere.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Visitor,
    Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Public,
    OwnerOnly,
}

impl Visibility {
    pub fn allows(self, role: Role) -> bool {
        self == Visibility::Public || role == Role::Owner
    }
}

/// What kind of information an item holds, which decides its default visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// FT8, WSPR, PSK31, Morse and other amateur contacts.
    HamContact,
    /// Spoken words on a known net, broadcast or weather station.
    PublicSpeech,
    /// Spoken words of amateurs and on CB, which anyone may hear by law. Shown to
    /// all along with the sound, live or when listening back, unless the owner
    /// keeps them. Only the owner can search for what somebody said.
    AmateurSpeech,
    /// Spoken words in any other conversation. Visitors may listen but never
    /// read or search these. This is a fixed rule, not a setting.
    PrivateSpeech,
    Aircraft,
    /// APRS and similar: often a private person's car or home.
    PositionReport,
    Pager,
    /// Weather fax, NAVTEX, time stations, weather alerts.
    PublicService,
    /// Tire sensors, meters, mesh chat.
    Neighborhood,
}

impl Topic {
    pub fn default_visibility(self) -> Visibility {
        match self {
            Topic::HamContact | Topic::PublicSpeech | Topic::AmateurSpeech | Topic::PublicService => Visibility::Public,
            Topic::PrivateSpeech | Topic::Aircraft | Topic::PositionReport | Topic::Pager | Topic::Neighborhood => {
                Visibility::OwnerOnly
            }
        }
    }

    /// Whether someone may search for this later.
    pub fn can_be_searched(self, role: Role) -> bool {
        self.default_visibility().allows(role) && (self != Topic::AmateurSpeech || role == Role::Owner)
    }

    /// Whether the owner may open this topic to visitors in Settings.
    pub fn can_be_public(self) -> bool {
        self != Topic::PrivateSpeech
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_speech_never_reaches_visitors() {
        assert!(!Topic::PrivateSpeech.default_visibility().allows(Role::Visitor));
        assert!(!Topic::PrivateSpeech.can_be_public());
        assert!(Topic::PrivateSpeech.default_visibility().allows(Role::Owner));
    }

    #[test]
    fn amateurs_can_be_read_live_but_not_looked_up() {
        assert!(Topic::AmateurSpeech.default_visibility().allows(Role::Visitor));
        assert!(
            !Topic::AmateurSpeech.can_be_searched(Role::Visitor) && Topic::AmateurSpeech.can_be_searched(Role::Owner)
        );
        assert!(
            Topic::PublicSpeech.can_be_searched(Role::Visitor) && !Topic::PrivateSpeech.can_be_searched(Role::Visitor)
        );
    }

    #[test]
    fn sensitive_topics_start_closed() {
        for t in [Topic::Aircraft, Topic::PositionReport, Topic::Pager, Topic::Neighborhood] {
            assert!(!t.default_visibility().allows(Role::Visitor), "{t:?}");
        }
    }
}

//! Developer-authored intent metadata. No model, network or background work.
//! An annotation applies to this control, not its children. The development
//! agent surface is separate from application authorization and accessibility.

/// Stable, locale-independent names paired with short, static descriptions.
/// The compact agent tools omit field values and never infer an action from
/// the text of a label. Use a public status only for non-sensitive values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentHint {
    /// Allow a checked click on this control.
    Action(&'static str, &'static str),
    /// Allow a checked click and text commit while focused.
    Input(&'static str, &'static str),
    /// Include the value of a status node in semantic updates.
    PublicStatus(&'static str),
    /// Omit this node from the compact agent context.
    Private,
}

impl AgentHint {
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Action(id, _) | Self::Input(id, _) | Self::PublicStatus(id) => Some(id),
            Self::Private => None,
        }
    }

    pub fn valid_for(self, role: crate::accesskit::Role, embedded: bool) -> bool {
        use crate::accesskit::Role;
        let Some(id) = self.name() else {
            return false;
        };
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return false;
        }
        match self {
            Self::PublicStatus(_) => role == Role::Status,
            Self::Input(..) => {
                !embedded
                    && matches!(
                        role,
                        Role::TextInput | Role::MultilineTextInput | Role::Search
                    )
            }
            Self::Action(..) => true,
            Self::Private => false,
        }
    }
}

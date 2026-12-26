use std::fmt;
use zeroize::Zeroizing;

/// Valeur sensible. `{:?}` affiche `•••`, la mémoire est effacée à la libération, et il n'y a ni
/// `Display` ni `Serialize` : la valeur ne sort que par [`Secret::expose`], facile à rechercher.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

/// Ce qui remplace un secret à l'affichage.
pub(crate) const MASK: &str = "•••";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_value_and_expose_gives_it() {
        let secret = Secret::new("sentinelle");
        assert_eq!(format!("{secret:?}"), "•••");
        assert_eq!(secret.expose(), "sentinelle");
    }
}

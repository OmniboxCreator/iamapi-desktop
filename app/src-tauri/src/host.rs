//! Ce que l'application demande au système : dialogues, presse-papiers, fenêtre.

use crate::api::{ResponseId, Settings};
use std::io;
use std::path::{Path, PathBuf};

/// Un trait parce que les essais n'ont ni bureau, ni fenêtre. L'application n'a que [`crate::window::Window`].
pub trait Host: Send + Sync {
    /// Dossier choisi. Attend la réponse de l'utilisateur.
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;
    /// Fichier JSON choisi. Attend de même.
    fn pick_file(&self, title: &str) -> Option<PathBuf>;
    /// Où enregistrer un fichier, sous ce nom ou un autre. Attend la réponse. Le système demande avant de remplacer.
    fn save_as(&self, title: &str, name: &str) -> Option<PathBuf>;
    /// Fichiers choisis, un seul sauf si `many`. Vide : l'utilisateur renonce.
    fn pick_files(&self, title: &str, many: bool) -> Vec<PathBuf>;
    /// Ouvre cette adresse, en `http` ou en `https`, dans le navigateur du système. Rend la main aussitôt : rien ne dit s'il
    /// s'est ouvert.
    fn browse(&self, address: &str);
    /// Montre la page de cette réponse dans la fenêtre isolée, et remplace la précédente. Faux : refusé par le système.
    /// `is_made` : celle que ses scripts ont préparée, dans une fenêtre à elle.
    fn preview(&self, response: &ResponseId, title: &str, is_made: bool) -> bool;
    /// Remet devant la page que des scripts ont préparée, si elle est encore ouverte.
    fn raise_page(&self);
    /// Question dont la réponse prudente est `no`. Attend la réponse.
    fn confirm(&self, question: &str, yes: &str, no: &str) -> bool;
    /// Met ce fichier ou ce dossier à la corbeille du système.
    fn trash(&self, place: &Path) -> io::Result<()>;
    /// Jamais de copie en ligne. `sensitive` : pas d'historique non plus. Faux : refusé par le système.
    fn copy(&self, text: &str, sensitive: bool) -> bool;
    /// Thème de la barre de titre et zoom.
    fn dress(&self, settings: &Settings);
    /// La première image est à l'écran.
    fn painted(&self);
}

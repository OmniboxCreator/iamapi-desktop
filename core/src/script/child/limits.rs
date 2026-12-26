//! Limites que l'enfant s'impose avant de lire son premier message : ensuite, un script pourrait être en train de l'attaquer.
//!
//! La limite de mémoire de QuickJS ne couvre ni ce que Rust garde pour le script, ni un défaut du moteur. Celle-ci arrête tout le
//! processus : le parent voit une connexion coupée, et lance un autre enfant.

use std::io;

/// Trois fois celle du moteur : lui, puis les textes en route entre lui et le parent, puis les variables.
const PROCESS_MEMORY: usize = 768 << 20;

/// Mémoire du processus, et rien de ce qu'elle contient dans un vidage sur le disque : elle porte des secrets.
#[cfg(target_os = "linux")]
pub(super) fn apply() -> io::Result<()> {
    use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};
    // Vaut aussi quand le système confie les vidages à un programme. Les autres programmes de la session ne peuvent plus non plus lire
    // cette mémoire.
    set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    let limit = Some(PROCESS_MEMORY as u64);
    let limit = Rlimit {
        current: limit,
        maximum: limit,
    };
    Ok(setrlimit(Resource::As, limit)?)
}

/// Un « Job Object » : mémoire, aucun autre processus, et ni boîte de dialogue ni rapport à Microsoft après un plantage.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "aucune bibliothèque sûre ne limite la mémoire d'un Job Object"
)]
pub(super) fn apply() -> io::Result<()> {
    use std::mem::size_of;
    use std::ptr::{from_ref, null};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            ActiveProcessLimit: 1,
            ..Default::default()
        },
        ProcessMemoryLimit: PROCESS_MEMORY,
        ..Default::default()
    };
    let checked = |done: i32| match done {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    };
    // SAFETY : `limits` est du type que demande `JobObjectExtendedLimitInformation`, et sa taille est la sienne. Le Job Object n'est jamais
    // fermé : il doit vivre autant que ce processus.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        checked(i32::from(!job.is_null()))?;
        checked(SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            from_ref(&limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ))?;
        checked(AssignProcessToJobObject(job, GetCurrentProcess()))
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn apply() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

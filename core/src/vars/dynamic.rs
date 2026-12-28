//! Variables générées à la substitution. L'import vérifie les noms sans tirer de valeurs.

use time::OffsetDateTime;

pub(crate) fn generator(name: &str) -> Option<fn() -> Result<String, getrandom::Error>> {
    Some(match name {
        "$guid" | "$randomUUID" => || {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes)?;
            Ok(uuid::Builder::from_random_bytes(bytes)
                .into_uuid()
                .to_string())
        },
        "$timestamp" => || Ok(OffsetDateTime::now_utc().unix_timestamp().to_string()),
        "$isoTimestamp" => || {
            let now = OffsetDateTime::now_utc();
            Ok(format!(
                "{}T{:02}:{:02}:{:02}.{:03}Z",
                now.date(),
                now.hour(),
                now.minute(),
                now.second(),
                now.millisecond()
            ))
        },
        "$randomInt" => || Ok((getrandom::u32()? % 1001).to_string()),
        "$randomBoolean" => || Ok((getrandom::u32()? & 1 == 1).to_string()),
        "$randomFirstName" => first,
        "$randomLastName" => last,
        "$randomFullName" => || Ok(format!("{} {}", first()?, last()?)),
        "$randomUserName" => || Ok(format!("{}.{}", first()?, getrandom::u32()?)),
        "$randomEmail" | "$randomExampleEmail" => {
            || Ok(format!("user{}@example.org", getrandom::u32()?))
        }
        "$randomHexColor" => || Ok(format!("#{:06x}", getrandom::u32()? & 0xff_ffff)),
        _ => return None,
    })
}

fn first() -> Result<String, getrandom::Error> {
    let names = [
        "Alex", "Lou", "Aaron", "Mia", "Sam", "Robin", "Lola", "Nora",
    ];
    Ok(names[(getrandom::u32()? & 7) as usize].into())
}

fn last() -> Result<String, getrandom::Error> {
    let names = [
        "Martin", "Smith", "Lee", "Wang", "Roy", "Rossi", "Garcia", "Perez",
    ];
    Ok(names[(getrandom::u32()? & 7) as usize].into())
}

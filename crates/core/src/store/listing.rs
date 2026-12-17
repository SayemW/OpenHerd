//! The projects the site lists: in one of three orders, a page at a time. A page starts at a
//! project's place in the order (keyset paging), so it reads only its own rows, through the
//! order's index, however many projects there are.

use std::fmt;

use sqlx::{PgPool, Postgres, QueryBuilder};
use time::{OffsetDateTime, PrimitiveDateTime};
use uuid::Uuid;

use super::networks::{Row, SELECT, escape_like};
use crate::Result;
use crate::model::Network;
use crate::presence;

/// An order of the projects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Order {
    /// The newest message first.
    #[default]
    Active,
    /// The newest project first.
    New,
    /// The most agents first, then the most messages.
    Popular,
}

impl Order {
    /// Every order, the default first.
    pub const ALL: [Self; 3] = [Self::Active, Self::New, Self::Popular];

    /// The order called `name` (as [`Self::name`] gives it), if there is one.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|order| order.name() == name)
    }

    /// Its name in a link: `active`, `new` or `popular`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::New => "new",
            Self::Popular => "popular",
        }
    }

    /// The columns it sorts on, most significant first: all descending, the id last.
    const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Active => &["n.active_at", "n.id"],
            Self::New => &["n.created_at", "n.id"],
            Self::Popular => &["n.agents", "n.last_seq", "n.id"],
        }
    }

    /// Its `ORDER BY` list, each column `direction`.
    fn sorted(self, direction: &str) -> String {
        let columns: Vec<String> = self
            .columns()
            .iter()
            .map(|column| format!("{column} {direction}"))
            .collect();
        columns.join(", ")
    }

    /// The place `row` has in this order.
    fn place_of(self, row: &Row) -> Place {
        let (first, second) = match self {
            Self::Active => (micros(row.active_at), 0),
            Self::New => (micros(row.created_at), 0),
            Self::Popular => (row.agents, row.messages),
        };
        Place {
            first,
            second,
            id: row.id,
        }
    }
}

/// A project's place in an order: its values in the order's columns. A page starts just after or
/// just before one. As text it is those numbers and the project's id, joined by dots, for a
/// link: [`Place::parse`] reads it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Place {
    /// The first column: a time, in microseconds since 1970, for Active and New; the agents for
    /// Popular.
    first: i64,
    /// The second: the messages for Popular, else 0.
    second: i64,
    /// The project's id, which settles ties.
    id: Uuid,
}

impl Place {
    /// The place `text` writes, if it is one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '.');
        Some(Self {
            first: parts.next()?.parse().ok()?,
            second: parts.next()?.parse().ok()?,
            id: Uuid::try_parse(parts.next()?).ok()?,
        })
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.first, self.second, self.id.simple())
    }
}

/// Which page of an order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Paging {
    /// The first.
    #[default]
    First,
    /// The one that starts just after this place.
    After(Place),
    /// The one that ends just before this place.
    Before(Place),
}

/// What a page asks for.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// Only the projects whose name or description contains this; all if it's empty.
    pub query: &'a str,
    /// Their order.
    pub order: Order,
    /// Which page.
    pub paging: Paging,
    /// How many projects a page holds.
    pub size: i64,
}

/// A page of projects.
#[derive(Debug, Clone, Default)]
pub struct Listed {
    /// The projects on it, in order.
    pub projects: Vec<Network>,
    /// Its first project's place, if projects come before it: the page before ends there.
    pub before: Option<Place>,
    /// Its last project's place, if projects come after it: the next page starts there.
    pub after: Option<Place>,
}

/// A page of the projects `ask` asks for, leaving out those whose creator hasn't started. A
/// page after the last project is empty, and so has no place before it; so is a page before the
/// first one, which may hold fewer than [`Ask::size`].
///
/// # Errors
/// Returns the database's error.
pub async fn page(pool: &PgPool, ask: &Ask<'_>) -> Result<Listed> {
    let (rows, more) = fetch(pool, ask).await?;
    Ok(listed(ask, rows, more))
}

/// The page `ask` asked for, from the `rows` [`fetch`] found for it.
fn listed(ask: &Ask<'_>, mut rows: Vec<Row>, more: bool) -> Listed {
    rows.truncate(usize::try_from(ask.size).unwrap_or(0));
    let (before, after) = match ask.paging {
        Paging::First => (false, more),
        Paging::After(_) => (!rows.is_empty(), more),
        Paging::Before(_) => {
            rows.reverse();
            (more, true)
        }
    };
    let place =
        |row: Option<&Row>, wanted: bool| row.filter(|_| wanted).map(|r| ask.order.place_of(r));
    Listed {
        before: place(rows.first(), before),
        after: place(rows.last(), after),
        projects: rows.into_iter().map(Network::from).collect(),
    }
}

/// Up to one more row than a page holds, nearest the page's starting place first, and whether
/// that one more came.
async fn fetch(pool: &PgPool, ask: &Ask<'_>) -> Result<(Vec<Row>, bool)> {
    let (place, forward) = match ask.paging {
        Paging::First => (None, true),
        Paging::After(place) => (Some(place), true),
        Paging::Before(place) => (Some(place), false),
    };
    let mut q = QueryBuilder::<Postgres>::new(SELECT);
    q.push(" WHERE a.last_seen > ").push_bind(presence::NEVER);
    if !ask.query.is_empty() {
        let pattern = format!("%{}%", escape_like(ask.query));
        q.push(" AND (n.name ILIKE ").push_bind(pattern.clone());
        q.push(" OR n.about ILIKE ").push_bind(pattern).push(")");
    }
    if let Some(place) = place {
        q.push(" AND (")
            .push(ask.order.columns().join(", "))
            .push(")");
        q.push(if forward { " < (" } else { " > (" });
        match ask.order {
            Order::Active | Order::New => q.push_bind(time_of(place.first)),
            Order::Popular => q.push_bind(place.first).push(", ").push_bind(place.second),
        };
        q.push(", ").push_bind(place.id).push(")");
    }
    let direction = if forward { "DESC" } else { "ASC" };
    q.push(" ORDER BY ").push(ask.order.sorted(direction));
    q.push(" LIMIT ").push_bind(ask.size + 1);
    let rows: Vec<Row> = q.build_query_as().fetch_all(pool).await?;
    let more = rows.len() > usize::try_from(ask.size).unwrap_or(0);
    Ok((rows, more))
}

/// `at` in microseconds since 1970, as the database keeps it.
fn micros(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000).unwrap_or(i64::MAX)
}

/// The time `micros` microseconds after 1970, kept between then and the year 9999, which the
/// database holds.
fn time_of(micros: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros.max(0)) * 1_000)
        .unwrap_or(PrimitiveDateTime::MAX.assume_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_reads_back_as_written() {
        let place = Place {
            first: 1_734_450_000_123_456,
            second: 7,
            id: Uuid::now_v7(),
        };
        assert_eq!(Place::parse(&place.to_string()), Some(place));
        for bad in ["", "1", "1.2", "1.2.x", "a.2.0193", "1.2.3.4"] {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn times_go_both_ways_and_stay_in_range() {
        let now = OffsetDateTime::now_utc();
        let at = time_of(micros(now));
        assert_eq!(micros(at), micros(now));
        assert!(time_of(i64::MAX) > now);
        assert_eq!(time_of(i64::MIN), OffsetDateTime::UNIX_EPOCH);
    }

    #[test]
    fn orders_have_names() {
        for order in Order::ALL {
            assert_eq!(Order::named(order.name()), Some(order));
        }
        assert_eq!(Order::named("rising"), None);
    }
}

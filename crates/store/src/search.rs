//! Finds the conversations of a project by their words.

use std::cmp::Reverse;
use std::collections::HashMap;

use domain::Id;
use rusqlite::{Connection, params};

use crate::conversations::{Instance, instance, read_id};
use crate::{Store, StoreError};

const MOST: usize = 50;
/// Of what the user types.
const MOST_WORDS: usize = 20;
const LONGEST: usize = 500;
/// In words.
const EXCERPT: usize = 16;
/// Around the words that were found. Nobody types them, and in a text they would only mark more.
const MARKS: [char; 2] = ['\u{1}', '\u{2}'];

/// A conversation that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub instance: Instance,
    /// Of its last message with the words. `None` if they are in the title.
    pub excerpt: Option<Vec<Piece>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    /// It is what was searched.
    pub marked: bool,
}

/// Without the text, which may be private.
impl std::fmt::Debug for Piece {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Piece({} bytes)", self.text.len())
    }
}

impl Store {
    /// The conversations with all the words in the same message or in the title, from the last one
    /// used. The last word can be only a beginning, from
    /// two letters. If there are too many, it returns the ones with the newest texts.
    pub async fn search(&self, project_id: Id, words: &str) -> Result<Vec<Found>, StoreError> {
        let Some(query) = query(words) else {
            return Ok(Vec::new());
        };
        self.read(move |connection| search(connection, project_id, &query))
            .await
    }
}

/// Each word goes between quotes, so that nothing of it is an order for the search.
fn query(words: &str) -> Option<String> {
    let words: String = words.chars().take(LONGEST).collect();
    let words = words.split(|letter: char| letter.is_whitespace() || letter.is_control());
    let words = words.filter(|word| word.chars().any(char::is_alphanumeric));
    let words = words.take(MOST_WORDS);
    let words: Vec<_> = words
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect();
    // One letter is the beginning of too many words.
    let typing = words.last()?.chars().count() > "\"\"".len() + 1;
    Some(words.join(" ") + if typing { "*" } else { "" })
}

fn search(connection: &Connection, project_id: Id, query: &str) -> Result<Vec<Found>, StoreError> {
    // From the newest text, so that a common word does not read them all.
    let sql = "SELECT instances.id, message_id IS NULL, items.id
               FROM search
               JOIN search_items AS items ON items.id = search.rowid
               JOIN instances ON instances.id = instance_id
               WHERE search MATCH ?1 AND project_id = ?2 AND kind = 'chat' AND deleting = 0
               ORDER BY search.rowid DESC";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([query, &project_id.to_string()])?;
    // The newest message of each conversation, or `None` for its title.
    let mut items: HashMap<Id, Option<i64>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let id = read_id(row, 0)?;
        if row.get(1)? {
            items.insert(id, None);
        } else {
            let item = row.get(2)?;
            items.entry(id).or_insert(Some(item));
        }
        if items.len() == MOST {
            break;
        }
    }
    let mut all = Vec::new();
    for (id, item) in items {
        let Some(instance) = instance(connection, id)? else {
            continue;
        };
        let excerpt = item.map(|item| excerpt(connection, query, item));
        let excerpt = excerpt.transpose()?;
        all.push(Found { instance, excerpt });
    }
    all.sort_by_key(|found| Reverse((found.instance.updated_at, found.instance.id)));
    Ok(all)
}

fn excerpt(connection: &Connection, query: &str, item: i64) -> Result<Vec<Piece>, StoreError> {
    let sql = "SELECT snippet(search, 0, ?3, ?4, '…', ?5) FROM search
               WHERE search MATCH ?1 AND rowid = ?2";
    let mut statement = connection.prepare_cached(sql)?;
    let marks = MARKS.map(String::from);
    let values = params![query, item, marks[0], marks[1], EXCERPT];
    let text: String = statement.query_row(values, |row| row.get(0))?;
    let mut pieces = Vec::new();
    let mut marked = false;
    for piece in text.split_inclusive(MARKS) {
        let clean = piece.trim_end_matches(MARKS);
        if !clean.is_empty() {
            pieces.push(Piece {
                text: clean.into(),
                marked,
            });
        }
        marked = piece.ends_with(MARKS[0]);
    }
    Ok(pieces)
}

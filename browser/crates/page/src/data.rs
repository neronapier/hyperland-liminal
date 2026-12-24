//! What is said to the main process about the databases of a page (`indexedDB`), and what it answers. The keys go written
//! so that their bytes have the same order as them: whoever keeps them does not need to understand them.
use crate::{wire, wire::Blob};

/// How a key that is a number begins. After it come its bits, so that the lower ones go first.
pub const NUMBER: u8 = 1;

wire! {
    /// All of them are of a connection, that has the number that the page gives it.
    #[derive(Clone, PartialEq, Debug)]
    pub enum Order {
        /// Without `version`, the one that it has.
        Open { name: String, version: Option<u64> },
        Delete { name: String },
        List,
        /// It has heard that another one wants to change the version.
        Heard,
        Begin { tx: u64, stores: Vec<String>, write: bool },
        Do { tx: u64, request: u64, work: Work },
        Commit { tx: u64 },
        Abort { tx: u64 },
        /// When what it has begun finishes.
        Close,
        /// Now, with everything left undone.
        Quit,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum Work {
        /// Without `key`, the next number. `entries` go by the name of the index; one without bytes is the key itself.
        Put { store: String, key: Option<Blob>, value: Blob, entries: Vec<(String, Blob)>, add: bool },
        Scan { store: String, scan: Scan },
        Count { store: String, index: Option<String>, range: Range },
        Remove { store: String, range: Range },
        // From here on, only when the version changes.
        NewStore { store: Store },
        DropStore { name: String },
        NewIndex { store: String, index: Index },
        DropIndex { store: String, name: String },
        /// Those of what there was before the index: the key in it and the one of the record.
        Fill { store: String, index: String, entries: Vec<(Blob, Blob)> },
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug, Default)]
    pub struct Range {
        pub low: Option<Blob>,
        pub high: Option<Blob>,
        pub low_open: bool,
        pub high_open: bool,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug, Default)]
    pub struct Scan {
        pub index: Option<String>,
        pub range: Range,
        /// The last one that was seen: the key in the index and the one of the record.
        pub after: Option<(Blob, Blob)>,
        pub back: bool,
        /// One for each key of the index.
        pub unique: bool,
        pub skip: u32,
        pub limit: u32,
        pub values: bool,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub struct Store {
        pub name: String,
        /// As JSON.
        pub path: String,
        pub numbers: bool,
        pub indexes: Vec<Index>,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub struct Index {
        pub name: String,
        pub path: String,
        pub unique: bool,
        pub many: bool,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub struct Row {
        pub key: Blob,
        /// The one of the record, if it was looked for by an index.
        pub main: Option<Blob>,
        pub value: Option<Blob>,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum News {
        Opened { version: u64, stores: Vec<Store> },
        /// It has a transaction with the number of the connection.
        Upgrade { old: u64, new: u64, stores: Vec<Store> },
        /// Another one waits for this one to close. Without `new`, to delete it.
        Wanted { old: u64, new: Option<u64> },
        Blocked { old: u64, new: Option<u64> },
        Deleted { old: u64 },
        Names { all: Vec<(String, u64)> },
        /// The person has deleted the data.
        Lost,
        Key { request: u64, key: Blob },
        /// `more`: they did not fit.
        Rows { request: u64, rows: Vec<Row>, more: bool },
        Count { request: u64, count: u64 },
        Done { request: u64 },
        /// `request`: it can also be the connection itself. `error` is the name that the page sees.
        Failed { request: u64, error: String },
        Finished { tx: u64, error: Option<String> },
    }
}

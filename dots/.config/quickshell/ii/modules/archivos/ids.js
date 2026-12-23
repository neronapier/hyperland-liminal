.pragma library

// QML's Set and Map look through everything on each access. With twenty thousand files that takes seconds,
// so here the number of the file is its position in an array.

/** Numbers without repeating, in the order they are given. */
function ids(list) {
    const marks = [], kept = [];
    for (let i = 0; i < list.length; i++) {
        const id = list[i];
        if (marks[id]) continue;
        marks[id] = true;
        kept.push(id);
    }
    return { list: kept, size: kept.length, has: id => marks[id] === true };
}

/** Rows by their number. */
function table() {
    const rows = [];
    return {
        get: id => rows[id],
        set: (id, row) => rows[id] = row,
        delete: id => rows[id] = undefined
    };
}

/** Texts without repeating. */
function texts(list) {
    const marks = Object.create(null);
    let size = 0;
    for (const t of list) {
        if (marks[t]) continue;
        marks[t] = true;
        size++;
    }
    return { list: list, size: size, has: t => marks[t] === true };
}

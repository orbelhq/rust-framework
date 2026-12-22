CREATE TABLE books (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title VARCHAR(80) NOT NULL,
    pages BIGINT,
    lent BOOLEAN NOT NULL,
    added TIMESTAMP NOT NULL,
    UNIQUE (title, pages)
);

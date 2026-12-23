CREATE TABLE books (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    title VARCHAR(80) NOT NULL,
    isbn VARCHAR(13) UNIQUE,
    pages BIGINT,
    lent BOOLEAN NOT NULL,
    added TIMESTAMP NOT NULL,
    CONSTRAINT books_edition UNIQUE (title, pages)
);

CREATE TABLE books (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    title VARCHAR(80) NOT NULL,
    pages BIGINT,
    lent BOOLEAN NOT NULL,
    added TIMESTAMP NOT NULL,
    UNIQUE (title, pages)
);

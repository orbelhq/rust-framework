# Upgrade guide

Each version that requires a change in your code has a section here, newest first. The complete list of what changed is
in [CHANGELOG.md](CHANGELOG.md).

Before 1.0, any version may need a change. The three crates move together: write the new version after the `=` of
`orbel`, `orbel-check` and `orbel-console` in `Cargo.toml`, run `cargo update -p orbel -p orbel-check -p orbel-console`,
then `cargo xtask check`, which names most of the lines to change.

## From 0.1.0-alpha.4 to 0.1.0-alpha.5

`Table::try_update` and `Table::try_delete` replace `update_if` and `delete_if`, and refuse with an error of your own.
The closure of `try_update` checks the model and changes it. The first `?` is an error of the storage, the second one
is the refusal:

```rust
// Before
products.update_if(id, |product| in_stock(product), |product| product.stock -= 1).await?

// After: `Product::take_one` is the rule of the model, and returns a `Result`
products.try_update(id, Product::take_one).await??
```

A use case that `orbel make` wrote takes `allow: impl FnOnce(&Product) -> orbel::Result<()>`. Give it an error `E`: the
handler, which gives `precondition.check(stored)`, does not change.

```rust
pub(crate) async fn update<E: From<StorageError> + Send + 'static>(
    &self,
    id: i64,
    input: UpdateProduct,
    allow: impl FnOnce(&Product) -> Result<(), E> + Send + 'static,
) -> Result<Option<Product>, E> {
    let change = |stored: &mut Product| {
        allow(stored)?;
        *stored = input.applied_to(stored.clone());
        Ok(())
    };

    self.0.try_update(id, change).await?
}
```

`delete` takes the same `E` and `allow`, returns `Result<bool, E>`, and ends with `self.0.try_delete(id, allow).await?`.

`StorageError::Refused` is gone: remove its arm from your `match`. A refusal no longer ends a transaction: return the
error, or drop the transaction, when it must store nothing.

`cargo xtask check` refuses what is of HTTP in `orbel`, such as `Problem`, `Result` or `StatusCode`, in the
`application`, `domain` and `infrastructure` layers. Give the use cases of the domain an error of their own, an enum
with a `From<StorageError>`, and write `impl From<ThatError> for Problem` in `interface`, which chooses each status. The
domain `users` of the [skeleton](https://github.com/orbelhq/rust) shows it.

## From 0.1.0-alpha.3 to 0.1.0-alpha.4

- The API refuses to start with `RouteError::Misplaced` when `require_session`, `layer`, `summary` or `mcp` comes before
  the routes of its router: write it after the routes that it is for. Those that followed `require_session` were open to
  all.
- Open one `Storage` and clone it: `Storage::Json` holds a `JsonFolder`, which its clones share.
- A field that serde writes and that `Model::values` forgets answers `StorageError::MissingColumn`: add it to `values`.
  Move a `rename_all` or a `flatten` of a model to its answer.
- `cargo xtask check` refuses `sqlx` outside the `infrastructure` layer: move the queries there. A model keeps its
  attributes, with their full path: `#[derive(sqlx::FromRow)]`, without the `use`.
- It also reads every manifest of the repository and the code that a macro call holds, and refuses other ways around its
  rules, which [CHANGELOG.md](CHANGELOG.md) lists. Fix what it names: no setting turns these rules off.
- `StorageError::Unavailable` holds any error, no longer that of sqlx alone.

## From 0.1.0-alpha.2 to 0.1.0-alpha.3

- `src/routes/api.rs` lists the domains of each version, and replaces `src/routes.rs` and `src/routes/v1.rs`. Take it
  from the [skeleton](https://github.com/orbelhq/rust), with `src/context.rs`. The routes of a domain move to
  `src/<domain>/interface/routes.rs`, a function that takes the `Context` and that the façade of the domain gives.
- `StorageError::Duplicate` and `StorageError::Reference` replace `Conflict`: another row has the value, or a foreign key
  refuses the change. Both are still a `409`. `StorageError::Full` holds the error.
- `Config::from_variables` takes `Variables`, which any pairs of texts collect into.
- An answer such as `(StatusCode, Json<T>)` no longer compiles as that of a handler, since the OpenAPI document would
  say `200`: return `Created`, `NoContent`, or a type of your own that implements `Describe`.
- `xtask/src/main.rs` is a pinned file: take it from the skeleton. The `orbel` crates need an exact version, without
  `[patch]` nor `[replace]`. `#[rustfmt::skip]`, `#[coverage]` and a `cfg` on anything but a test, a feature or a
  platform are refused.
- With JSON files, the API refuses to start when it cannot create a file in `STORAGE_PATH`: give it the right to write.

A project older than 0.1.0-alpha.2 starts again from the skeleton: its domains had another layout.

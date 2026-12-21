use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Ident, LitStr, Result, Variant};

/// The implementations of `orbel::input::Field` and of the name of each variant, for an enum without fields.
pub(crate) fn expand(declared: &DeriveInput) -> Result<TokenStream> {
    let variants = unit_variants(declared)?;
    let names = variants.iter().map(|variant| name(variant)).collect::<Result<Vec<_>>>()?;
    let field = field(&declared.ident, &variants, &names);
    let naming = naming(&declared.ident, &variants, &names);

    Ok(quote! { #field #naming })
}

fn field(ident: &Ident, variants: &[&Variant], names: &[String]) -> TokenStream {
    let expected = format!("must be one of: {}", names.join(", "));
    let read = reading(variants, names);

    quote! {
        #[automatically_derived]
        impl ::orbel::input::Field for #ident {
            const EXPECTED: &'static str = #expected;

            fn schema() -> ::orbel::input::Schema {
                ::orbel::input::choices(&[#(#names),*])
            }

            #read
        }
    }
}

/// The conversion of a variant into its name.
fn naming(ident: &Ident, variants: &[&Variant], names: &[String]) -> TokenStream {
    let idents = variants.iter().map(|variant| &variant.ident);

    quote! {
        #[automatically_derived]
        impl ::core::convert::From<#ident> for &'static str {
            fn from(choice: #ident) -> Self {
                match choice {
                    #(#ident::#idents => #names,)*
                }
            }
        }
    }
}

/// The function that reads a variant from its name.
fn reading(variants: &[&Variant], names: &[String]) -> TokenStream {
    let idents = variants.iter().map(|variant| &variant.ident);

    quote! {
        fn from_text(text: &str) -> ::core::option::Option<Self> {
            match text {
                #(#names => ::core::option::Option::Some(Self::#idents),)*
                _ => ::core::option::Option::None,
            }
        }
    }
}

fn unit_variants(declared: &DeriveInput) -> Result<Vec<&Variant>> {
    let refusal = Error::new_spanned(&declared.ident, "Choice reads an enum whose variants have no fields");

    match &declared.data {
        Data::Enum(body) if body.variants.iter().all(is_unit) => Ok(body.variants.iter().collect()),
        _ => Err(refusal),
    }
}

const fn is_unit(variant: &Variant) -> bool {
    matches!(variant.fields, Fields::Unit)
}

/// The name of a variant on the wire: that of `#[choice("...")]`, or its own in snake case.
fn name(variant: &Variant) -> Result<String> {
    match variant.attrs.iter().find(|attribute| attribute.path().is_ident("choice")) {
        Some(attribute) => Ok(attribute.parse_args::<LitStr>()?.value()),
        None => Ok(snake_case(&variant.ident.to_string())),
    }
}

fn snake_case(name: &str) -> String {
    let spaced: String = name.chars().flat_map(|letter| word_break(letter).into_iter().chain([letter])).collect();

    spaced.trim_start_matches('_').to_lowercase()
}

/// An underscore before a capital letter.
fn word_break(letter: char) -> Option<char> {
    letter.is_uppercase().then_some('_')
}

#[cfg(test)]
mod tests {
    use syn::{DeriveInput, parse_quote};

    use super::expand;

    fn refusal(declared: &DeriveInput) -> Option<String> {
        expand(declared).err().map(|error| error.to_string())
    }

    #[test]
    fn names_each_variant() -> syn::Result<()> {
        let code = expand(&parse_quote!(
            enum Sort {
                NewestFirst,
                #[choice("-id")]
                Descending,
            }
        ))?
        .to_string();

        assert!(code.contains(r#"EXPECTED : & 'static str = "must be one of: newest_first, -id" ;"#));
        assert!(code.contains(r#"choices (& ["newest_first" , "-id"])"#));
        assert!(code.contains(r#""newest_first" => :: core :: option :: Option :: Some (Self :: NewestFirst)"#));
        assert!(code.contains(r#""-id" => :: core :: option :: Option :: Some (Self :: Descending)"#));
        Ok(())
    }

    #[test]
    fn refuses_what_is_no_plain_enum() {
        let expected = Some(String::from("Choice reads an enum whose variants have no fields"));

        assert_eq!(
            refusal(&parse_quote!(
                struct Sort {
                    id: u64,
                }
            )),
            expected
        );
        assert_eq!(
            refusal(&parse_quote!(
                enum Sort {
                    By(String),
                }
            )),
            expected
        );
    }

    #[test]
    fn refuses_a_name_that_is_no_text() {
        let message = refusal(&parse_quote!(
            enum Sort {
                #[choice(1)]
                Id,
            }
        ));

        assert_eq!(message.as_deref(), Some("expected string literal"));
    }
}

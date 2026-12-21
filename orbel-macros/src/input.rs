use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::{Attribute, Data, DeriveInput, Error, Field, Fields, LitInt, LitStr, Result};

/// A field of the struct: its name on the wire and its rules.
struct InputField<'input> {
    field: &'input Field,
    name: String,
    rules: Vec<TokenStream>,
}

/// The implementation of `orbel::Input` for a struct with named fields.
pub(crate) fn expand(declared: &DeriveInput) -> Result<TokenStream> {
    let fields = named_fields(declared)?.map(InputField::parse).collect::<Result<Vec<_>>>()?;
    let ident = &declared.ident;
    let locals: Vec<Ident> = (0..fields.len()).map(|index| format_ident!("field_{index}")).collect();
    let takes = fields.iter().map(InputField::take);
    let shapes = fields.iter().map(InputField::shape);
    let members = fields.iter().map(|field| &field.field.ident);

    Ok(quote! {
        #[automatically_derived]
        impl ::orbel::Input for #ident {
            fn read(fields: &mut ::orbel::input::Fields) -> ::core::option::Option<Self> {
                #(let #locals = #takes;)*
                ::core::option::Option::Some(Self { #(#members: #locals?),* })
            }

            fn describe(shape: &mut ::orbel::input::Shape) {
                #(#shapes;)*
            }
        }
    })
}

fn named_fields(declared: &DeriveInput) -> Result<impl Iterator<Item = &Field>> {
    match &declared.data {
        Data::Struct(body) if matches!(body.fields, Fields::Named(_)) => Ok(body.fields.iter()),
        _ => Err(Error::new_spanned(&declared.ident, "Input reads a struct with named fields")),
    }
}

impl<'input> InputField<'input> {
    fn parse(field: &'input Field) -> Result<Self> {
        let name = field.ident.as_ref().map(|ident| ident.unraw().to_string()).unwrap_or_default();
        let mut parsed = Self { field, name, rules: Vec::new() };

        for attribute in field.attrs.iter().filter(|attribute| attribute.path().is_ident("input")) {
            parsed.read(attribute)?;
        }

        Ok(parsed)
    }

    /// Reads `#[input(...)]`.
    fn read(&mut self, attribute: &Attribute) -> Result<()> {
        attribute.parse_nested_meta(|meta| self.set(&meta))
    }

    /// Reads one entry of `#[input(...)]`.
    fn set(&mut self, meta: &ParseNestedMeta<'_>) -> Result<()> {
        let key = meta.path.get_ident().map(ToString::to_string).unwrap_or_default();

        match key.as_str() {
            "name" => self.name = meta.value()?.parse::<LitStr>()?.value(),
            _ => self.rules.push(rule(&key, meta)?),
        }

        Ok(())
    }

    /// The expression that takes the field from the request.
    fn take(&self) -> TokenStream {
        let arguments = self.arguments();

        quote!(fields.take::#arguments)
    }

    /// The expression that adds the field to the schema of the input.
    fn shape(&self) -> TokenStream {
        let arguments = self.arguments();

        quote!(shape.field::#arguments)
    }

    /// The type of the field, its name and its rules.
    fn arguments(&self) -> TokenStream {
        let Self { field, name, rules } = self;
        let kind = &field.ty;

        quote!(<#kind>(#name, &[#(#rules),*]))
    }
}

/// The rule that `key` names: a format, or a bound with its value.
fn rule(key: &str, meta: &ParseNestedMeta<'_>) -> Result<TokenStream> {
    let bound = match key {
        "email" | "url" => None,
        "min" | "max" => Some(meta.value()?.parse::<LitInt>()?),
        _ => return Err(meta.error("unknown rule: use email, url, min, max or name")),
    };
    let constructor = &meta.path;

    Ok(quote!(::orbel::input::Rule::#constructor(#bound)))
}

#[cfg(test)]
mod tests {
    use syn::{DeriveInput, parse_quote};

    use super::expand;

    fn refusal(declared: &DeriveInput) -> Option<String> {
        expand(declared).err().map(|error| error.to_string())
    }

    #[test]
    fn takes_a_field_with_its_rules() -> syn::Result<()> {
        let code = expand(&parse_quote!(
            struct User {
                #[input(email, max = 254)]
                email: String,
            }
        ))?
        .to_string();
        let rules = "[:: orbel :: input :: Rule :: email () , :: orbel :: input :: Rule :: max (254)]";

        assert!(code.contains("impl :: orbel :: Input for User"));
        assert!(code.contains(&format!("fields . take :: < String > (\"email\" , & {rules})")));
        assert!(code.contains(&format!("shape . field :: < String > (\"email\" , & {rules})")));
        assert!(code.contains("Some (Self { email : field_0 ? })"));
        Ok(())
    }

    #[test]
    fn takes_a_field_by_its_name_on_the_wire() -> syn::Result<()> {
        let given = expand(&parse_quote!(
            struct Ticket {
                #[input(name = "type")]
                kind: Kind,
            }
        ))?
        .to_string();
        let raw = expand(&parse_quote!(
            struct Ticket {
                r#type: Kind,
            }
        ))?
        .to_string();

        assert!(given.contains("fields . take :: < Kind > (\"type\" , & [])"));
        assert!(raw.contains("fields . take :: < Kind > (\"type\" , & [])"));
        Ok(())
    }

    #[test]
    fn refuses_what_has_no_named_fields() {
        let expected = Some(String::from("Input reads a struct with named fields"));

        assert_eq!(
            refusal(&parse_quote!(
                enum Kind {
                    Early,
                }
            )),
            expected
        );
        assert_eq!(
            refusal(&parse_quote!(
                struct Pair(String, String);
            )),
            expected
        );
    }

    #[test]
    fn refuses_a_rule_that_it_does_not_know() {
        let unknown = refusal(&parse_quote!(
            struct User {
                #[input(uuid)]
                id: String,
            }
        ));
        let text = refusal(&parse_quote!(
            struct User {
                #[input(max = "80")]
                name: String,
            }
        ));

        assert_eq!(unknown.as_deref(), Some("unknown rule: use email, url, min, max or name"));
        assert_eq!(text.as_deref(), Some("expected integer literal"));
    }
}

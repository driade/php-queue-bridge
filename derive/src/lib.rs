use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, LitStr, parse_macro_input};

#[proc_macro_derive(FromPhpJob, attributes(php_job, serde))]
pub fn derive_job(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput), true)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_derive(FromPhpValue, attributes(php_job))]
pub fn derive_value(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput), false)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[derive(Default)]
struct Options {
    class: Option<LitStr>,
    field: Option<LitStr>,
    aliases: Vec<LitStr>,
    model: Option<LitStr>,
    model_aliases: Vec<LitStr>,
    connection: Option<LitStr>,
    with: Option<syn::Path>,
    load: Option<syn::Path>,
}

fn options(attrs: &[syn::Attribute], container: bool) -> syn::Result<Options> {
    let mut options = Options::default();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("php_job")) {
        attr.parse_nested_meta(|meta| {
            let slot = if container && meta.path.is_ident("class") {
                &mut options.class
            } else if !container && meta.path.is_ident("field") {
                &mut options.field
            } else if !container && meta.path.is_ident("alias") {
                options.aliases.push(meta.value()?.parse()?);
                return Ok(());
            } else if !container && meta.path.is_ident("model") {
                &mut options.model
            } else if !container && meta.path.is_ident("model_alias") {
                options.model_aliases.push(meta.value()?.parse()?);
                return Ok(());
            } else if !container && meta.path.is_ident("connection") {
                &mut options.connection
            } else if !container && meta.path.is_ident("with") && options.with.is_none() {
                options.with = Some(meta.value()?.parse()?);
                return Ok(());
            } else if !container && meta.path.is_ident("load") && options.load.is_none() {
                options.load = Some(meta.value()?.parse()?);
                return Ok(());
            } else {
                return Err(meta.error("unexpected or repeated PHP schema option"));
            };
            if slot.is_some() {
                return Err(meta.error("repeated PHP schema option"));
            }
            *slot = Some(meta.value()?.parse()?);
            Ok(())
        })?;
    }
    Ok(options)
}

fn model_type(ty: &syn::Type) -> (&syn::Type, bool) {
    if let syn::Type::Path(path) = ty {
        if let Some(segment) = path.path.segments.last() {
            if matches!(segment.ident.to_string().as_str(), "Vec" | "Option") {
                if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
                    if let Some(syn::GenericArgument::Type(inner)) = args.args.first() {
                        return (inner, segment.ident == "Vec");
                    }
                }
            }
        }
    }
    (ty, false)
}

fn serde_name(attrs: &[syn::Attribute], key: &str) -> syn::Result<Option<LitStr>> {
    type MetaList = syn::punctuated::Punctuated<syn::Meta, syn::Token![,]>;

    for attr in attrs.iter().filter(|attr| attr.path().is_ident("serde")) {
        for option in attr.parse_args_with(MetaList::parse_terminated)? {
            if !option.path().is_ident(key) {
                continue;
            }
            let option = match option {
                syn::Meta::NameValue(option) => Some(option),
                syn::Meta::List(options) => options
                    .parse_args_with(MetaList::parse_terminated)?
                    .into_iter()
                    .find_map(|option| match option {
                        syn::Meta::NameValue(option) if option.path.is_ident("deserialize") => {
                            Some(option)
                        }
                        _ => None,
                    }),
                syn::Meta::Path(_) => None,
            };
            if let Some(option) = option {
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(name),
                    ..
                }) = option.value
                {
                    return Ok(Some(name));
                }
            }
        }
    }
    Ok(None)
}

fn rename_all(field: &LitStr, rule: &LitStr) -> syn::Result<LitStr> {
    let name = field.value();
    let pascal = || {
        name.split('_')
            .filter(|word| !word.is_empty())
            .map(|word| {
                let mut chars = word.chars();
                let first = chars.next().unwrap();
                format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
            })
            .collect::<String>()
    };
    let renamed = match rule.value().as_str() {
        "lowercase" | "snake_case" => name,
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" => name.to_ascii_uppercase(),
        "PascalCase" => pascal(),
        "camelCase" => {
            let name = pascal();
            let mut chars = name.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
                None => name,
            }
        }
        "kebab-case" => name.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => name.to_ascii_uppercase().replace('_', "-"),
        _ => {
            return Err(syn::Error::new_spanned(
                rule,
                "unknown serde field rename rule",
            ));
        }
    };
    Ok(LitStr::new(&renamed, field.span()))
}

fn expand(input: DeriveInput, job: bool) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let case = if job {
        None
    } else {
        serde_name(&input.attrs, "rename_all")?
    };
    let class = options(&input.attrs, true)?
        .class
        .ok_or_else(|| syn::Error::new_spanned(name, "expected #[php_job(class = \"...\")]"))?;
    let Data::Struct(body) = input.data else {
        return Err(syn::Error::new_spanned(name, "expected a struct"));
    };
    let Fields::Named(fields) = body.fields else {
        return Err(syn::Error::new_spanned(name, "expected named fields"));
    };
    let mut mappings = Vec::new();
    let mut php_names = std::collections::HashSet::new();
    let mut mirror_fields = Vec::new();
    let mut names = Vec::new();
    let mut decode = Vec::new();
    let mut loaders = Vec::new();
    for field in fields.named {
        let options = options(&field.attrs, false)?;
        let mut mirror = field.clone();
        mirror
            .attrs
            .retain(|attribute| attribute.path().is_ident("serde"));
        mirror.vis = syn::Visibility::Inherited;
        mirror_fields.push(mirror);
        let ident = field.ident.as_ref().unwrap().clone();
        let rust = LitStr::new(ident.to_string().trim_start_matches("r#"), ident.span());
        let php = options.field.unwrap_or_else(|| rust.clone());
        let aliases = options.aliases;
        for name in std::iter::once(&php).chain(&aliases) {
            if !php_names.insert(name.value()) {
                return Err(syn::Error::new_spanned(
                    name,
                    "PHP property name already mapped",
                ));
            }
        }
        let rust = match serde_name(&field.attrs, "rename")? {
            Some(name) => name,
            None => match &case {
                Some(case) => rename_all(&rust, case)?,
                None => rust,
            },
        };
        let ty = field.ty;
        names.push(ident.clone());
        let model_aliases = options.model_aliases;
        if !model_aliases.is_empty() && (!job || options.model.is_none()) {
            return Err(syn::Error::new_spanned(
                &ident,
                "model_alias requires an Eloquent job field",
            ));
        }
        let load = options.load.is_some();
        if let Some(loader) = options.load {
            if !job || options.model.is_none() {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "load requires an Eloquent job field",
                ));
            }
            let relations = format_ident!("__php_relations_{}", ident);
            decode.push(quote! {
                let #relations = ::laravel_php_queue::__take_relations(&mut stored, #rust)?;
            });
            loaders.push(quote! {
                if !#relations.is_empty() {
                    #loader(&mut job.#ident, &#relations).await?;
                }
            });
        }
        let convert = match (options.model, options.connection, options.with) {
            (Some(model), connection, None) if job => {
                let (model_type, collection) = model_type(&ty);
                let connection = match connection {
                    Some(connection) => quote! { Some(#connection) },
                    None => quote! { None },
                };
                quote! {
                    |value| ::laravel_php_queue::__model_key(
                        value, #model, &[#(#model_aliases),*], #connection,
                        <#model_type as ::laravel::model::Model>::META.connection,
                        #collection, #load,
                    )
                }
            }
            (None, None, Some(path)) => quote! { #path },
            (None, None, None) => quote! { <#ty as ::laravel_php_queue::FromPhpValue>::convert },
            _ => {
                return Err(syn::Error::new_spanned(
                    ident,
                    "use with = path or declare an Eloquent model on a job field",
                ));
            }
        };
        mappings.push(
            quote! { ::laravel_php_queue::Field { php: #php, aliases: &[#(#aliases),*], rust: #rust, convert: #convert } },
        );
    }
    let schema = quote! { &[#(#mappings),*] };
    if job {
        let queueable = (!loaders.is_empty()).then(|| quote! {
            const _: () = {
                #[derive(::laravel::queue::Queueable)]
                struct PhpQueueFields { #(#mirror_fields),* }

                impl ::laravel::queue::Queueable for #name {
                    fn __store(&self, rows: &mut ::laravel::queue::__queueable::ModelRows)
                        -> ::laravel::Result<::laravel_php_queue::JsonValue>
                    {
                        let fields = PhpQueueFields { #(#names: self.#names.clone()),* };
                        ::laravel::queue::Queueable::__store(&fields, rows)
                    }

                    fn __assemble(stored: ::laravel_php_queue::JsonValue, rows: &::laravel::queue::__queueable::ModelRows)
                        -> ::laravel::Result<Self>
                    {
                        let PhpQueueFields { #(#names),* } =
                            <PhpQueueFields as ::laravel::queue::Queueable>::__assemble(stored, rows)?;
                        Ok(Self { #(#names),* })
                    }

                    async fn __restore(mut stored: ::laravel_php_queue::JsonValue) -> ::laravel::Result<Self> {
                        #(#decode)*
                        let PhpQueueFields { #(#names),* } =
                            <PhpQueueFields as ::laravel::queue::Queueable>::__restore(stored).await?;
                        let mut job = Self { #(#names),* };
                        #(#loaders)*
                        Ok(job)
                    }
                }
            };
        });
        Ok(quote! {
            #queueable
            ::laravel_php_queue::__inventory::submit! {
                ::laravel_php_queue::Mapping {
                    class: #class,
                    job: <#name as ::laravel_php_queue::__Job>::NAME,
                    fields: #schema,
                }
            }
        })
    } else {
        Ok(quote! {
            impl ::laravel_php_queue::FromPhpValue for #name {
                fn convert(value: &::laravel_php_queue::PhpValue) -> Result<::laravel_php_queue::JsonValue, String> {
                    ::laravel_php_queue::__object(value, #class, #schema)
                }
            }
        })
    }
}

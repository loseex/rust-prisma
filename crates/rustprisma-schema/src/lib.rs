use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Span {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub file: String,
    pub span: Span,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}:{}:{}: {}",
            self.file, self.span.line, self.span.column, self.message
        )
    }
}

impl std::error::Error for Diagnostic {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Schema {
    pub generator: Option<NamedBlock>,
    pub datasource: Option<NamedBlock>,
    pub models: Vec<Model>,
    pub enums: Vec<Enum>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedBlock {
    pub name: String,
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Property {
    pub name: String,
    pub value: Value,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Model {
    pub name: String,
    pub fields: Vec<Field>,
    pub attributes: Vec<Attribute>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    pub name: String,
    pub field_type: String,
    pub optional: bool,
    pub list: bool,
    pub attributes: Vec<Attribute>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Enum {
    pub name: String,
    pub values: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub arguments: Vec<Argument>,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Argument {
    pub name: Option<String>,
    pub value: Value,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Value {
    String(String),
    Number(String),
    Boolean(bool),
    Identifier(String),
    List(Vec<Value>),
    Call { name: String, arguments: Vec<Value> },
}

pub fn parse(source: &str, file: impl Into<String>) -> Result<Schema, Diagnostic> {
    Parser::new(source, file.into()).parse_schema()
}

pub fn parse_and_validate(
    source: &str,
    file: impl Into<String>,
) -> Result<Schema, Vec<Diagnostic>> {
    let file = file.into();
    let schema = parse(source, file.clone()).map_err(|error| vec![error])?;
    validate(&schema, file)?;
    Ok(schema)
}

pub fn validate(schema: &Schema, file: impl Into<String>) -> Result<(), Vec<Diagnostic>> {
    Validator::new(schema, file.into()).validate()
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum TokenKind {
    Identifier(String),
    String(String),
    Number(String),
    At,
    DoubleAt,
    LeftBrace,
    RightBrace,
    LeftBracket,
    RightBracket,
    LeftParen,
    RightParen,
    Comma,
    Colon,
    Dot,
    Question,
    Equals,
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    span: Span,
}

struct Lexer<'a> {
    chars: Vec<char>,
    file: &'a str,
    cursor: usize,
    offset: usize,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str, file: &'a str) -> Self {
        Self {
            chars: source.chars().collect(),
            file,
            cursor: 0,
            offset: 0,
            line: 1,
            column: 1,
        }
    }

    fn tokenize(mut self) -> Result<Vec<Token>, Diagnostic> {
        let mut tokens = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '\r' {
                self.advance();
                continue;
            }
            if ch == '\n' {
                let span = self.span();
                self.advance();
                tokens.push(Token {
                    kind: TokenKind::Newline,
                    span,
                });
                continue;
            }
            if ch.is_whitespace() {
                self.advance();
                continue;
            }
            if ch == '/' && self.peek_next() == Some('/') {
                while let Some(next) = self.peek() {
                    if next == '\n' {
                        break;
                    }
                    self.advance();
                }
                continue;
            }

            let span = self.span();
            let kind = match ch {
                '@' => {
                    self.advance();
                    if self.peek() == Some('@') {
                        self.advance();
                        TokenKind::DoubleAt
                    } else {
                        TokenKind::At
                    }
                }
                '{' => self.single(TokenKind::LeftBrace),
                '}' => self.single(TokenKind::RightBrace),
                '[' => self.single(TokenKind::LeftBracket),
                ']' => self.single(TokenKind::RightBracket),
                '(' => self.single(TokenKind::LeftParen),
                ')' => self.single(TokenKind::RightParen),
                ',' => self.single(TokenKind::Comma),
                ':' => self.single(TokenKind::Colon),
                '.' => self.single(TokenKind::Dot),
                '?' => self.single(TokenKind::Question),
                '=' => self.single(TokenKind::Equals),
                '"' => self.string_literal(span.clone())?,
                '-' | '0'..='9' => self.number(span.clone())?,
                _ if is_identifier_start(ch) => self.identifier(),
                _ => {
                    return Err(self.diagnostic(span, format!("unexpected character `{ch}`")));
                }
            };
            tokens.push(Token { kind, span });
        }
        tokens.push(Token {
            kind: TokenKind::Eof,
            span: self.span(),
        });
        Ok(tokens)
    }

    fn single(&mut self, kind: TokenKind) -> TokenKind {
        self.advance();
        kind
    }

    fn identifier(&mut self) -> TokenKind {
        let mut value = String::new();
        while self.peek().is_some_and(is_identifier_continue) {
            value.push(self.advance().unwrap());
        }
        TokenKind::Identifier(value)
    }

    fn number(&mut self, span: Span) -> Result<TokenKind, Diagnostic> {
        let mut value = String::new();
        if self.peek() == Some('-') {
            value.push(self.advance().unwrap());
        }
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            value.push(self.advance().unwrap());
        }
        if value == "-" {
            return Err(self.diagnostic(span, "expected digits after `-`".to_owned()));
        }
        if self.peek() == Some('.') && self.peek_next().is_some_and(|ch| ch.is_ascii_digit()) {
            value.push(self.advance().unwrap());
            while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                value.push(self.advance().unwrap());
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            value.push(self.advance().unwrap());
            if matches!(self.peek(), Some('+' | '-')) {
                value.push(self.advance().unwrap());
            }
            let exponent_start = value.len();
            while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                value.push(self.advance().unwrap());
            }
            if value.len() == exponent_start {
                return Err(self.diagnostic(span, "expected exponent digits".to_owned()));
            }
        }
        Ok(TokenKind::Number(value))
    }

    fn string_literal(&mut self, span: Span) -> Result<TokenKind, Diagnostic> {
        self.advance();
        let mut value = String::new();
        while let Some(ch) = self.peek() {
            match ch {
                '"' => {
                    self.advance();
                    return Ok(TokenKind::String(value));
                }
                '\\' => {
                    self.advance();
                    let escaped = match self.advance() {
                        Some('n') => '\n',
                        Some('r') => '\r',
                        Some('t') => '\t',
                        Some('"') => '"',
                        Some('\\') => '\\',
                        _ => {
                            return Err(self
                                .diagnostic(self.span(), "unsupported string escape".to_owned()));
                        }
                    };
                    value.push(escaped);
                }
                '\n' => {
                    return Err(self.diagnostic(span, "unterminated string literal".to_owned()));
                }
                _ => value.push(self.advance().unwrap()),
            }
        }
        Err(self.diagnostic(span, "unterminated string literal".to_owned()))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.cursor).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.cursor + 1).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.cursor += 1;
        self.offset += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(ch)
    }

    fn span(&self) -> Span {
        Span {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }

    fn diagnostic(&self, span: Span, message: String) -> Diagnostic {
        Diagnostic {
            file: self.file.to_owned(),
            span,
            message,
        }
    }
}

fn is_identifier_start(ch: char) -> bool {
    ch == '_' || ch.is_ascii_alphabetic()
}

fn is_identifier_continue(ch: char) -> bool {
    ch == '_' || ch.is_ascii_alphanumeric()
}

struct Parser {
    tokens: Vec<Token>,
    lexer_error: Option<Diagnostic>,
    cursor: usize,
    file: String,
}

impl Parser {
    fn new(source: &str, file: String) -> Self {
        let (tokens, lexer_error) = match Lexer::new(source, &file).tokenize() {
            Ok(tokens) => (tokens, None),
            Err(error) => (
                vec![Token {
                    kind: TokenKind::Eof,
                    span: error.span.clone(),
                }],
                Some(error),
            ),
        };
        Self {
            tokens,
            lexer_error,
            cursor: 0,
            file,
        }
    }

    fn parse_schema(mut self) -> Result<Schema, Diagnostic> {
        if let Some(error) = self.lexer_error.take() {
            return Err(error);
        }
        let mut schema = Schema {
            generator: None,
            datasource: None,
            models: Vec::new(),
            enums: Vec::new(),
        };
        self.skip_newlines();
        while !matches!(self.current().kind, TokenKind::Eof) {
            let (block_name, span) = self.expect_identifier("expected a block declaration")?;
            let (name, _) = self.expect_identifier("expected a block name")?;
            self.expect(TokenKind::LeftBrace, "expected `{` after block name")?;
            match block_name.as_str() {
                "generator" | "datasource" => {
                    let block = self.parse_named_block(name, span)?;
                    let target = if block_name == "generator" {
                        &mut schema.generator
                    } else {
                        &mut schema.datasource
                    };
                    if target.replace(block).is_some() {
                        return Err(self.error("duplicate top-level block"));
                    }
                }
                "model" => schema.models.push(self.parse_model(name, span)?),
                "enum" => schema.enums.push(self.parse_enum(name, span)?),
                _ => return Err(self.error(format!("unsupported block `{block_name}`"))),
            }
            self.skip_newlines();
        }
        Ok(schema)
    }

    fn parse_named_block(&mut self, name: String, span: Span) -> Result<NamedBlock, Diagnostic> {
        let mut properties = Vec::new();
        loop {
            self.skip_newlines();
            if self.consume(&TokenKind::RightBrace) {
                break;
            }
            if matches!(self.current().kind, TokenKind::Eof) {
                return Err(self.error("unterminated block"));
            }
            let (property, property_span) = self.expect_identifier("expected a property name")?;
            self.expect(TokenKind::Equals, "expected `=` after property name")?;
            let value = self.parse_value()?;
            properties.push(Property {
                name: property,
                value,
                span: property_span,
            });
            self.skip_line_end();
        }
        Ok(NamedBlock {
            name,
            properties,
            span,
        })
    }

    fn parse_model(&mut self, name: String, span: Span) -> Result<Model, Diagnostic> {
        let mut fields = Vec::new();
        let mut attributes = Vec::new();
        loop {
            self.skip_newlines();
            if self.consume(&TokenKind::RightBrace) {
                break;
            }
            if matches!(self.current().kind, TokenKind::Eof) {
                return Err(self.error("unterminated model"));
            }
            if self.consume(&TokenKind::DoubleAt) {
                attributes.push(self.parse_attribute_after_at(true)?);
                self.skip_line_end();
                continue;
            }
            let (field_name, field_span) = self.expect_identifier("expected a field name")?;
            let (field_type, _) = self.expect_identifier("expected a field type")?;
            let list = if self.consume(&TokenKind::LeftBracket) {
                self.expect(TokenKind::RightBracket, "expected `]` after relation list")?;
                true
            } else {
                false
            };
            let optional = self.consume(&TokenKind::Question);
            let mut field_attributes = Vec::new();
            while self.consume(&TokenKind::At) {
                field_attributes.push(self.parse_attribute_after_at(false)?);
            }
            fields.push(Field {
                name: field_name,
                field_type,
                optional,
                list,
                attributes: field_attributes,
                span: field_span,
            });
            self.skip_line_end();
        }
        Ok(Model {
            name,
            fields,
            attributes,
            span,
        })
    }

    fn parse_enum(&mut self, name: String, span: Span) -> Result<Enum, Diagnostic> {
        let mut values = Vec::new();
        loop {
            self.skip_newlines();
            if self.consume(&TokenKind::RightBrace) {
                break;
            }
            if matches!(self.current().kind, TokenKind::Eof) {
                return Err(self.error("unterminated enum"));
            }
            let (value, _) = self.expect_identifier("expected an enum value")?;
            values.push(value);
            while self.consume(&TokenKind::At) {
                self.parse_attribute_after_at(false)?;
            }
            self.skip_line_end();
        }
        Ok(Enum { name, values, span })
    }

    fn parse_attribute_after_at(&mut self, model_attribute: bool) -> Result<Attribute, Diagnostic> {
        let span = self.current().span.clone();
        let (name, _) = self.expect_identifier("expected an attribute name")?;
        let mut arguments = Vec::new();
        if self.consume(&TokenKind::LeftParen) {
            while !self.consume(&TokenKind::RightParen) {
                if matches!(self.current().kind, TokenKind::Eof | TokenKind::Newline) {
                    return Err(self.error("unterminated attribute arguments"));
                }
                let named_argument = matches!(self.current().kind, TokenKind::Identifier(_))
                    && matches!(self.peek_kind(1), Some(TokenKind::Colon));
                let argument_name = if named_argument {
                    let (argument_name, _) = self.expect_identifier("expected argument name")?;
                    self.expect(TokenKind::Colon, "expected `:` after argument name")?;
                    Some(argument_name)
                } else {
                    None
                };
                arguments.push(Argument {
                    name: argument_name,
                    value: self.parse_value()?,
                });
                if self.consume(&TokenKind::Comma) {
                    continue;
                }
                if !matches!(self.current().kind, TokenKind::RightParen) {
                    return Err(self.error("expected `,` or `)` in attribute arguments"));
                }
            }
        }
        Ok(Attribute {
            name: if model_attribute {
                format!("@@{name}")
            } else {
                name
            },
            arguments,
            span,
        })
    }

    fn parse_value(&mut self) -> Result<Value, Diagnostic> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::String(value) => Ok(Value::String(value)),
            TokenKind::Number(value) => Ok(Value::Number(value)),
            TokenKind::Identifier(value) if value == "true" => Ok(Value::Boolean(true)),
            TokenKind::Identifier(value) if value == "false" => Ok(Value::Boolean(false)),
            TokenKind::Identifier(name) if self.consume(&TokenKind::LeftParen) => {
                let mut arguments = Vec::new();
                while !self.consume(&TokenKind::RightParen) {
                    arguments.push(self.parse_value()?);
                    if self.consume(&TokenKind::Comma) {
                        continue;
                    }
                    if !matches!(self.current().kind, TokenKind::RightParen) {
                        return Err(self.error("expected `,` or `)` in function call"));
                    }
                }
                Ok(Value::Call { name, arguments })
            }
            TokenKind::Identifier(name) => Ok(Value::Identifier(name)),
            TokenKind::LeftBracket => {
                let mut values = Vec::new();
                while !self.consume(&TokenKind::RightBracket) {
                    values.push(self.parse_value()?);
                    if self.consume(&TokenKind::Comma) {
                        continue;
                    }
                    if !matches!(self.current().kind, TokenKind::RightBracket) {
                        return Err(self.error("expected `,` or `]` in list"));
                    }
                }
                Ok(Value::List(values))
            }
            _ => Err(Diagnostic {
                file: self.file.clone(),
                span: token.span,
                message: "expected a value".to_owned(),
            }),
        }
    }

    fn expect_identifier(&mut self, message: &str) -> Result<(String, Span), Diagnostic> {
        match self.advance().clone() {
            Token {
                kind: TokenKind::Identifier(value),
                span,
            } => Ok((value, span)),
            token => Err(Diagnostic {
                file: self.file.clone(),
                span: token.span,
                message: message.to_owned(),
            }),
        }
    }

    fn expect(&mut self, expected: TokenKind, message: &str) -> Result<(), Diagnostic> {
        if self.consume(&expected) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }

    fn consume(&mut self, expected: &TokenKind) -> bool {
        if std::mem::discriminant(&self.current().kind) == std::mem::discriminant(expected) {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn skip_newlines(&mut self) {
        while self.consume(&TokenKind::Newline) {}
    }

    fn skip_line_end(&mut self) {
        self.skip_newlines();
    }

    fn current(&self) -> &Token {
        self.tokens.get(self.cursor).unwrap()
    }

    fn advance(&mut self) -> &Token {
        let cursor = self.cursor;
        if !matches!(self.current().kind, TokenKind::Eof) {
            self.cursor += 1;
        }
        &self.tokens[cursor]
    }

    fn peek_kind(&self, offset: usize) -> Option<&TokenKind> {
        self.tokens
            .get(self.cursor + offset)
            .map(|token| &token.kind)
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            file: self.file.clone(),
            span: self.current().span.clone(),
            message: message.into(),
        }
    }
}

struct Validator<'a> {
    schema: &'a Schema,
    file: String,
    errors: Vec<Diagnostic>,
}

impl<'a> Validator<'a> {
    fn new(schema: &'a Schema, file: String) -> Self {
        Self {
            schema,
            file,
            errors: Vec::new(),
        }
    }

    fn validate(mut self) -> Result<(), Vec<Diagnostic>> {
        self.validate_named_block(self.schema.generator.as_ref(), "generator");
        self.validate_named_block(self.schema.datasource.as_ref(), "datasource");
        if let Some(datasource) = &self.schema.datasource {
            if let Some(provider) = property(datasource, "provider") {
                if !matches!(provider, Value::String(value) if value == "postgresql") {
                    self.push(
                        &datasource.span,
                        "MVP currently supports only datasource provider `postgresql`",
                    );
                }
            } else {
                self.push(
                    &datasource.span,
                    "datasource is missing its `provider` property",
                );
            }
            if let Some(url) = property(datasource, "url") {
                let valid_url = matches!(url, Value::String(_))
                    || matches!(url, Value::Call { name, arguments } if name == "env" && arguments.len() == 1 && matches!(arguments.first(), Some(Value::String(_))));
                if !valid_url {
                    self.push(
                        &datasource.span,
                        "datasource `url` must be a string or `env(\"NAME\")`",
                    );
                }
            } else {
                self.push(&datasource.span, "datasource is missing its `url` property");
            }
        } else {
            self.errors.push(Diagnostic {
                file: self.file.clone(),
                span: Span {
                    offset: 0,
                    line: 1,
                    column: 1,
                },
                message: "schema is missing a datasource block".to_owned(),
            });
        }

        let mut model_names = std::collections::HashSet::new();
        let mut enum_names = std::collections::HashSet::new();
        for model in &self.schema.models {
            if !model_names.insert(model.name.as_str()) {
                self.push(&model.span, format!("duplicate model `{}`", model.name));
            }
        }
        for enumeration in &self.schema.enums {
            if !enum_names.insert(enumeration.name.as_str()) {
                self.push(
                    &enumeration.span,
                    format!("duplicate enum `{}`", enumeration.name),
                );
            }
            if model_names.contains(enumeration.name.as_str()) {
                self.push(
                    &enumeration.span,
                    format!(
                        "`{}` is declared as both a model and an enum",
                        enumeration.name
                    ),
                );
            }
            let mut values = std::collections::HashSet::new();
            for value in &enumeration.values {
                if !values.insert(value.as_str()) {
                    self.push(&enumeration.span, format!("duplicate enum value `{value}`"));
                }
            }
        }

        for model in &self.schema.models {
            self.validate_model(model, &model_names, &enum_names);
        }
        if self.schema.models.is_empty() {
            self.errors.push(Diagnostic {
                file: self.file.clone(),
                span: Span {
                    offset: 0,
                    line: 1,
                    column: 1,
                },
                message: "schema must declare at least one model".to_owned(),
            });
        }
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors)
        }
    }

    fn validate_named_block(&mut self, block: Option<&NamedBlock>, kind: &str) {
        if let Some(block) = block {
            let mut names = std::collections::HashSet::new();
            for property in &block.properties {
                if !names.insert(property.name.as_str()) {
                    self.push(
                        &property.span,
                        format!("duplicate {kind} property `{}`", property.name),
                    );
                }
            }
        }
    }

    fn validate_model(
        &mut self,
        model: &Model,
        model_names: &std::collections::HashSet<&str>,
        enum_names: &std::collections::HashSet<&str>,
    ) {
        let mut field_names = std::collections::HashSet::new();
        let mut id_count = 0;
        for field in &model.fields {
            if !field_names.insert(field.name.as_str()) {
                self.push(
                    &field.span,
                    format!("duplicate field `{}` in model `{}`", field.name, model.name),
                );
            }
            let scalar =
                is_scalar(&field.field_type) || enum_names.contains(field.field_type.as_str());
            let relation = model_names.contains(field.field_type.as_str());
            if !scalar && !relation {
                self.push(
                    &field.span,
                    format!("unknown field type `{}`", field.field_type),
                );
            }
            if field.list && !relation {
                self.push(&field.span, "only relation fields may be lists");
            }
            if scalar && field.list {
                self.push(
                    &field.span,
                    "scalar list fields are not supported in the MVP",
                );
            }

            for attribute in &field.attributes {
                match attribute.name.as_str() {
                    "id" => {
                        id_count += 1;
                        if field.optional || field.list || relation {
                            self.push(
                                &attribute.span,
                                "`@id` requires a non-nullable scalar field",
                            );
                        }
                    }
                    "unique" | "map" | "updatedAt" | "default" | "relation" => {}
                    name => self.push(
                        &attribute.span,
                        format!("unsupported field attribute `@{name}`"),
                    ),
                }
                if attribute.name == "default" {
                    self.validate_default(attribute);
                }
                if attribute.name == "relation" {
                    self.validate_relation(model, field, attribute, model_names);
                }
            }
        }
        if id_count > 1 {
            self.push(
                &model.span,
                format!("model `{}` has more than one field-level `@id`", model.name),
            );
        } else if id_count == 0 {
            self.push(
                &model.span,
                format!(
                    "model `{}` must have one field-level `@id` in the MVP",
                    model.name
                ),
            );
        }
        for attribute in &model.attributes {
            if attribute.name == "@@id" {
                self.push(
                    &attribute.span,
                    "composite `@@id` is not supported in the MVP; use one field-level `@id`",
                );
            } else if !matches!(attribute.name.as_str(), "@@unique" | "@@map") {
                self.push(
                    &attribute.span,
                    format!("unsupported model attribute `{}`", attribute.name),
                );
            }
        }
    }

    fn validate_default(&mut self, attribute: &Attribute) {
        let Some(value) = attribute.arguments.first().map(|argument| &argument.value) else {
            self.push(&attribute.span, "`@default` requires a value");
            return;
        };
        if let Value::Call { name, .. } = value {
            if !matches!(name.as_str(), "autoincrement" | "now" | "uuid" | "cuid") {
                self.push(
                    &attribute.span,
                    format!("unsupported default function `{name}`"),
                );
            }
        }
    }

    fn validate_relation(
        &mut self,
        model: &Model,
        field: &Field,
        attribute: &Attribute,
        model_names: &std::collections::HashSet<&str>,
    ) {
        if !model_names.contains(field.field_type.as_str()) {
            self.push(
                &attribute.span,
                "`@relation` can only be used on a model relation field",
            );
        }
        for argument in &attribute.arguments {
            let Some(name) = argument.name.as_deref() else {
                continue;
            };
            if !matches!(
                name,
                "fields" | "references" | "name" | "onDelete" | "onUpdate"
            ) {
                self.push(
                    &attribute.span,
                    format!("unsupported relation argument `{name}`"),
                );
            }
            if matches!(name, "fields" | "references") && !matches!(argument.value, Value::List(_))
            {
                self.push(
                    &attribute.span,
                    format!("relation argument `{name}` must be a list"),
                );
            }
        }
        let Some(target_model) = self
            .schema
            .models
            .iter()
            .find(|candidate| candidate.name == field.field_type)
        else {
            return;
        };

        let current_relation_name = relation_name(attribute);
        let inverse_candidates = target_model
            .fields
            .iter()
            .filter(|candidate| {
                candidate.field_type == model.name
                    && (target_model.name != model.name || candidate.name != field.name)
                    && candidate
                        .attributes
                        .iter()
                        .find(|candidate| candidate.name == "relation")
                        .and_then(relation_name)
                        == current_relation_name
            })
            .collect::<Vec<_>>();
        let inverse = match inverse_candidates.as_slice() {
            [] => {
                self.push(
                    &attribute.span,
                    format!(
                        "relation `{}` has no inverse relation field on `{}`",
                        field.name, target_model.name
                    ),
                );
                None
            }
            [inverse] => Some(*inverse),
            _ => {
                self.push(
                    &attribute.span,
                    format!(
                        "relation `{}` has an ambiguous inverse relation on `{}`; add a relation name",
                        field.name, target_model.name
                    ),
                );
                inverse_candidates.first().copied()
            }
        };

        let local = list_argument(attribute, "fields");
        let references = list_argument(attribute, "references");
        if local.is_some() != references.is_some() {
            self.push(
                &attribute.span,
                "relation `fields` and `references` must be specified together",
            );
        }

        let inverse_attribute = inverse.and_then(|inverse| {
            inverse
                .attributes
                .iter()
                .find(|candidate| candidate.name == "relation")
        });
        let inverse_local =
            inverse_attribute.and_then(|attribute| list_argument(attribute, "fields"));
        let inverse_references =
            inverse_attribute.and_then(|attribute| list_argument(attribute, "references"));
        if inverse_local.is_some() != inverse_references.is_some() {
            self.push(
                &inverse_attribute.unwrap().span,
                "relation `fields` and `references` must be specified together",
            );
        }
        let current_has_foreign_key = local.is_some() && references.is_some();
        let inverse_has_foreign_key = inverse_local.is_some() && inverse_references.is_some();
        if current_has_foreign_key && inverse_has_foreign_key {
            self.push(
                &attribute.span,
                "relation foreign-key fields must be specified on only one side",
            );
        }
        let owner = if current_has_foreign_key {
            Some((model, field, attribute, local.unwrap(), references.unwrap()))
        } else if inverse_has_foreign_key {
            let inverse = inverse.unwrap();
            let inverse_attribute = inverse_attribute.unwrap();
            Some((
                target_model,
                inverse,
                inverse_attribute,
                inverse_local.unwrap(),
                inverse_references.unwrap(),
            ))
        } else {
            None
        };
        let Some((owner_model, owner_field, owner_attribute, local, references)) = owner else {
            self.push(
                &attribute.span,
                "relation must define `fields` and `references` on exactly one side",
            );
            return;
        };
        if owner_field.list {
            self.push(
                &owner_attribute.span,
                "relation foreign-key fields must be defined on a singular relation field",
            );
        }
        if local.len() != references.len() || local.is_empty() {
            self.push(
                &owner_attribute.span,
                "relation `fields` and `references` must have the same non-zero length",
            );
        }
        if local.len() > 1 || references.len() > 1 {
            self.push(
                &owner_attribute.span,
                "composite relation keys are not supported",
            );
        }

        let referenced_model = if owner_model.name == model.name {
            target_model
        } else {
            model
        };
        for (local_name, referenced_name) in local.iter().zip(&references) {
            let local_field = owner_model
                .fields
                .iter()
                .find(|candidate| candidate.name == *local_name);
            let referenced_field = referenced_model
                .fields
                .iter()
                .find(|candidate| candidate.name == *referenced_name);
            match (local_field, referenced_field) {
                (Some(local_field), Some(referenced_field)) => {
                    if model_names.contains(local_field.field_type.as_str()) {
                        self.push(
                            &owner_attribute.span,
                            format!("relation local field `{local_name}` must be scalar"),
                        );
                    }
                    if local_field.field_type != referenced_field.field_type {
                        self.push(
                            &owner_attribute.span,
                            "relation local and referenced fields must have matching types",
                        );
                    }
                    if owner_field.optional != local_field.optional {
                        self.push(
                            &owner_attribute.span,
                            "relation field optionality must match its foreign-key field",
                        );
                    }
                    let one_to_one = !field.list && inverse.is_some_and(|inverse| !inverse.list);
                    if one_to_one
                        && !local_field
                            .attributes
                            .iter()
                            .any(|attribute| matches!(attribute.name.as_str(), "id" | "unique"))
                    {
                        self.push(
                            &owner_attribute.span,
                            "one-to-one relation foreign-key field must be unique",
                        );
                    }
                }
                (None, _) => self.push(
                    &owner_attribute.span,
                    format!("relation references unknown local field `{local_name}`"),
                ),
                (_, None) => self.push(
                    &owner_attribute.span,
                    format!(
                        "relation references unknown field `{referenced_name}` on `{}`",
                        referenced_model.name
                    ),
                ),
            }
        }
        for name in references {
            match referenced_model
                .fields
                .iter()
                .find(|candidate| candidate.name == name)
            {
                None => {}
                Some(target)
                    if !target
                        .attributes
                        .iter()
                        .any(|attribute| matches!(attribute.name.as_str(), "id" | "unique")) =>
                {
                    self.push(
                        &owner_attribute.span,
                        format!(
                            "relation target field `{name}` on `{}` must be unique",
                            referenced_model.name
                        ),
                    );
                }
                Some(_) => {}
            }
        }
    }

    fn push(&mut self, span: &Span, message: impl Into<String>) {
        self.errors.push(Diagnostic {
            file: self.file.clone(),
            span: span.clone(),
            message: message.into(),
        });
    }
}

fn property<'a>(block: &'a NamedBlock, name: &str) -> Option<&'a Value> {
    block
        .properties
        .iter()
        .find(|property| property.name == name)
        .map(|property| &property.value)
}

fn is_scalar(value: &str) -> bool {
    matches!(
        value,
        "Int"
            | "BigInt"
            | "Float"
            | "Decimal"
            | "Boolean"
            | "String"
            | "DateTime"
            | "LocalDateTime"
            | "Json"
            | "Bytes"
    )
}

fn list_argument<'a>(attribute: &'a Attribute, name: &str) -> Option<Vec<&'a str>> {
    let argument = attribute
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some(name))?;
    let Value::List(values) = &argument.value else {
        return None;
    };
    Some(
        values
            .iter()
            .filter_map(|value| match value {
                Value::Identifier(value) => Some(value.as_str()),
                _ => None,
            })
            .collect(),
    )
}

fn relation_name(attribute: &Attribute) -> Option<&str> {
    attribute
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some("name"))
        .or_else(|| {
            attribute
                .arguments
                .iter()
                .find(|argument| argument.name.is_none())
        })
        .and_then(|argument| match &argument.value {
            Value::String(value) | Value::Identifier(value) => Some(value.as_str()),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::{Value, parse_and_validate};

    const VALID_SCHEMA: &str = r#"
generator client {
  provider = "rustprisma"
  output = "../src/generated"
}

datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}

model User {
  id Int @id @default(autoincrement())
  email String @unique
  name String?
  posts Post[]
}

model Post {
  id Int @id @default(autoincrement())
  title String
  authorId Int
  author User @relation(fields: [authorId], references: [id])
}
"#;

    #[test]
    fn parses_and_validates_the_documented_postgresql_schema() {
        let schema = parse_and_validate(VALID_SCHEMA, "prisma/schema.prisma").unwrap();

        assert_eq!(schema.models.len(), 2, "parsed schema: {schema:#?}");
        assert_eq!(schema.models[0].fields[2].name, "name");
        assert!(schema.models[0].fields[2].optional);
        let relation = &schema.models[1].fields[3].attributes[0];
        assert_eq!(relation.name, "relation");
        assert!(matches!(relation.arguments[0].value, Value::List(_)));
    }

    #[test]
    fn reports_semantic_errors_with_source_locations() {
        let invalid = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model User {
  id Int @id
  id String
  posts Missing[]
}
"#;

        let diagnostics = parse_and_validate(invalid, "schema.prisma").unwrap_err();

        assert!(diagnostics.len() >= 2);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.file == "schema.prisma")
        );
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.span.line > 0 && diagnostic.span.column > 0)
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate field"))
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("unknown field type"))
        );
    }

    #[test]
    fn reports_malformed_syntax_at_the_error_location() {
        let error = parse_and_validate(
            "datasource db {\n  provider = \"postgresql\"\n  url = env(\"DATABASE_URL\"\n}\n",
            "schema.prisma",
        )
        .unwrap_err()
        .remove(0);

        assert_eq!(error.file, "schema.prisma");
        assert_eq!(error.span.line, 3);
        assert!(error.message.contains("expected `,` or `)`"));
    }

    #[test]
    fn parses_decimal_defaults_and_reports_utf8_byte_offsets() {
        let schema = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model Price {
  id Int @id
  amount Decimal @default(9.99e-2)
}
"#;
        let parsed = parse_and_validate(schema, "schema.prisma").unwrap();
        let default = &parsed.models[0].fields[1].attributes[0].arguments[0].value;
        assert_eq!(default, &Value::Number("9.99e-2".to_owned()));

        let error = super::parse("// é\n!", "schema.prisma").unwrap_err();
        assert_eq!(error.span.offset, 6);
        assert_eq!(error.span.line, 2);
        assert_eq!(error.span.column, 1);
    }

    #[test]
    fn rejects_ambiguous_inverse_relation_fields() {
        let schema = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model User {
  id Int @id
  posts Post[]
  featuredPosts Post[]
}
model Post {
  id Int @id
  userId Int
  user User @relation(fields: [userId], references: [id])
}
"#;

        let diagnostics = parse_and_validate(schema, "schema.prisma").unwrap_err();

        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("ambiguous inverse relation") })
        );
    }

    #[test]
    fn rejects_composite_relation_keys_until_they_are_supported() {
        let schema = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model Parent {
  id Int @id
  tenantId Int @unique
  children Child[]
}
model Child {
  id Int @id
  parentId Int
  tenantId Int
  parent Parent @relation(fields: [parentId, tenantId], references: [id, tenantId])
}
"#;

        let diagnostics = parse_and_validate(schema, "schema.prisma").unwrap_err();

        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("composite relation keys are not supported")
        }));
    }

    #[test]
    fn validates_one_to_one_relations_with_unique_foreign_keys() {
        let schema = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model User {
  id Int @id
  profile Profile?
}
model Profile {
  id Int @id
  userId Int @unique
  user User @relation(fields: [userId], references: [id])
}
"#;

        assert!(parse_and_validate(schema, "schema.prisma").is_ok());
    }

    #[test]
    fn matches_multiple_relations_by_positional_name() {
        let schema = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model User {
  id Int @id
  sent Message[] @relation("Sent")
  received Message[] @relation("Received")
}
model Message {
  id Int @id
  senderId Int
  receiverId Int
  sender User @relation("Sent", fields: [senderId], references: [id])
  receiver User @relation("Received", fields: [receiverId], references: [id])
}
"#;

        assert!(parse_and_validate(schema, "schema.prisma").is_ok());
    }

    #[test]
    fn requires_a_datasource_url() {
        let diagnostics = parse_and_validate(
            "datasource db {\n  provider = \"postgresql\"\n}\nmodel User {\n  id Int @id\n}\n",
            "schema.prisma",
        )
        .unwrap_err();

        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("missing its `url`"))
        );
    }
}

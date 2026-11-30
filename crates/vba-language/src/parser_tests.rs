//! Parser tests: fixture-driven coverage of the approved grammar subset and
//! error-recovery behavior.

use crate::lexer::lex;
use crate::parser::{DiagnosticSeverity, ModuleKind, ModuleMember, SymbolKind, Visibility, parse};

#[test]
fn parses_sub_and_function_procedures_with_symbols() {
    let tokens = lex(
        "Sub DoThing(ByVal count As Long)\r\n  count = count + 1\r\nEnd Sub\r\nFunction Name() As String\r\nEnd Function\r\n",
    );
    let module = parse(&tokens);
    let procedures: Vec<_> = module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Procedure {
                name, is_function, ..
            } => Some((name, is_function)),
            _ => None,
        })
        .collect();
    assert_eq!(
        procedures,
        vec![
            (&"DoThing".to_string(), &false),
            (&"Name".to_string(), &true),
        ]
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.name == "DoThing" && symbol.kind == SymbolKind::Procedure)
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.name == "count" && symbol.kind == SymbolKind::Parameter)
    );
}

#[test]
fn parses_property_accessors() {
    let tokens = lex(
        "Property Get Caption() As String\r\nEnd Property\r\nProperty Let Caption(v As String)\r\nEnd Property\r\n",
    );
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Property { name, property_kind, .. } if name == "Caption"
    )));
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::PropertyGet)
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::PropertyLet)
    );
}

#[test]
fn parses_type_definitions_and_enums() {
    let tokens = lex(
        "Type Point\r\n  x As Long\r\n  y As Long\r\nEnd Type\r\nEnum Color\r\n  Red\r\n  Green\r\nEnd Enum\r\n",
    );
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::TypeDefinition { name, members: 2, .. } if name == "Point"
    )));
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Enumeration { name, members, .. } if name == "Color" && members.len() == 2
    )));
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::EnumMember && symbol.name == "Red")
    );
}

#[test]
fn unterminated_procedure_produces_error_and_terminates() {
    let tokens = lex("Sub Broken\r\n  x = 1\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0010"),
        "{:?}",
        module.diagnostics
    );
    // The member is still recorded (recovery keeps the discovered symbol).
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Broken"
    )));
}

#[test]
fn unexpected_tokens_recover_at_statement_boundaries() {
    let tokens = lex("Sub Ok\r\nEnd Sub\r\n@@@@\nSub Ok2\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0002" || diagnostic.code == "VBA0001"),
        "unexpected tokens must be reported: {:?}",
        module.diagnostics
    );
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Ok2"
    )));
}

#[test]
fn deep_nesting_is_bounded_and_terminates() {
    let mut source = String::new();
    for _ in 0..40 {
        source.push_str("If x Then\r\n");
    }
    for _ in 0..40 {
        source.push_str("End If\r\n");
    }
    source.push_str("Sub Main\r\nEnd Sub\r\n");
    let tokens = lex(&source);
    let module = parse(&tokens);
    // The parse terminates and Main is discovered.
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Main"
    )));
}

#[test]
fn empty_and_whitespace_source_parse_cleanly() {
    let module = parse(&lex("\r\n\r\n' only a comment\r\n"));
    assert!(module.diagnostics.is_empty());
}

#[test]
fn diagnostics_are_bounded() {
    let mut source = String::new();
    for _ in 0..500 {
        source.push_str("@@@\n");
    }
    let module = parse(&lex(&source));
    assert!(module.diagnostics.len() <= 200);
}

#[test]
fn option_and_attribute_statements_recorded() {
    let tokens = lex("Option Explicit\r\nAttribute VB_Name = \"m\"\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .options
            .iter()
            .any(|option| option.contains("Explicit"))
    );
    assert!(
        module
            .attributes
            .iter()
            .any(|attribute| attribute.contains("VB_Name"))
    );
}

#[test]
fn unsupported_constructs_are_not_semantic_errors() {
    // A Declare statement is recorded as an unsupported-mode member with an
    // informational diagnostic only if the grammar cannot model it.
    let tokens = lex("Declare PtrSafe Function Beep Lib \"winmm\" (ByVal t As Long) As Long\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .members
            .iter()
            .any(|member| matches!(member, ModuleMember::Declare { .. }))
    );
    // No confirmed semantic error is claimed for the declare statement itself.
    assert!(
        !module
            .diagnostics
            .iter()
            .any(
                |diagnostic| diagnostic.severity == DiagnosticSeverity::Error
                    && diagnostic.message.contains("Declare")
            )
    );
}

#[test]
fn locals_inside_procedure_bodies_are_collected_with_container() {
    let tokens = lex("Sub Main()\r\nDim count As Long\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(module.symbols.iter().any(|symbol| symbol.name == "count"
        && symbol.kind == SymbolKind::Variable
        && symbol.container.as_deref() == Some("Main")));
}

#[test]
fn ast_is_serializable() {
    let tokens = lex("Sub Main()\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    let json = serde_json::to_string(&module).unwrap();
    let round: crate::parser::Module = serde_json::from_str(&json).unwrap();
    assert_eq!(round.members.len(), module.members.len());
}

// ---- T3-05 semantic parser tests ----

#[test]
fn static_is_a_lifetime_modifier_not_visibility() {
    let tokens = lex("Static Sub Main()\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure {
            is_static: true,
            visibility: Visibility::None,
            ..
        }
    )));
    // Static before a module-level Dim is invalid: warning, not visibility.
    let tokens = lex("Static Dim x As Long\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0021"
                && diagnostic.severity == DiagnosticSeverity::Warning)
    );
}

#[test]
fn visibility_modifiers_are_recorded() {
    let tokens = lex(
        "Private Sub A()\r\nEnd Sub\r\nPublic Function B() As Long\r\nEnd Function\r\nGlobal C As Long\r\n",
    );
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member, ModuleMember::Procedure { name, visibility: Visibility::Private, .. } if name == "A")));
    assert!(module.members.iter().any(|member| matches!(
        member, ModuleMember::Procedure { name, visibility: Visibility::Public, is_function: true, .. } if name == "B")));
    assert!(module.members.iter().any(|member| matches!(
        member, ModuleMember::Variable { name, visibility: Visibility::Global, .. } if name == "C")));
}

#[test]
fn friend_and_global_applicability_follows_module_kind() {
    // Class module: Friend is fine, Global warns.
    let class_source =
        "Attribute VB_GlobalNamespace = False\r\nFriend Sub A()\r\nEnd Sub\r\nGlobal B As Long\r\n";
    let module = parse(&lex(class_source));
    assert_eq!(module.module_kind, ModuleKind::Class);
    assert!(!module
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "VBA0021" && diagnostic.message.contains("Friend")));
    assert!(module
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "VBA0021" && diagnostic.message.contains("Global")));
    // Standard module: Global is fine, Friend warns.
    let module = parse(&lex("Friend Sub A()\r\nEnd Sub\r\n"));
    assert_eq!(module.module_kind, ModuleKind::Standard);
    assert!(module
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "VBA0021" && diagnostic.message.contains("Friend")));
}

#[test]
fn property_accessors_sharing_a_name_are_not_duplicates() {
    let tokens = lex(
        "Property Get Caption() As String\r\nEnd Property\r\nProperty Let Caption(v As String)\r\nEnd Property\r\nProperty Set Caption(o As Object)\r\nEnd Property\r\n",
    );
    let module = parse(&tokens);
    assert!(
        !module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0020"),
        "{:?}",
        module.diagnostics
    );
}

#[test]
fn duplicate_module_level_declarations_are_warned() {
    let tokens = lex("Sub Foo()\r\nEnd Sub\r\nSub Foo()\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert_eq!(
        module
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "VBA0020")
            .count(),
        1
    );
    // A value declaration colliding with a procedure is also a duplicate.
    let tokens = lex("Sub Foo()\r\nEnd Sub\r\nDim Foo As Long\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0020")
    );
}

#[test]
fn duplicate_parameters_and_locals_are_warned() {
    let tokens = lex("Sub F(a As Long, a As Long)\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0020"
                && diagnostic.message.contains("parameter"))
    );
    let tokens = lex("Sub F()\r\nDim x As Long\r\nDim x As Long\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0020"
                && diagnostic.message.contains("procedure scope"))
    );
}

#[test]
fn parameters_preserve_byval_byref_optional_default_paramarray_and_arrays() {
    let tokens = lex(
        "Sub F(Optional ByVal caption As String = \"hi\", ByRef count() As Long, ParamArray rest())\r\nEnd Sub\r\n",
    );
    let module = parse(&tokens);
    let parameters: Vec<_> = module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Procedure { parameters, .. } => Some(parameters.clone()),
            _ => None,
        })
        .next()
        .unwrap_or_default();
    assert_eq!(parameters.len(), 3, "{parameters:?}");
    assert!(parameters[0].is_optional && parameters[0].is_byval);
    assert_eq!(parameters[0].type_text.as_deref(), Some("String"));
    assert!(parameters[0].default_text.is_some());
    assert!(parameters[1].is_byref && parameters[1].is_array && !parameters[1].is_param_array);
    assert_eq!(parameters[1].type_text.as_deref(), Some("Long"));
    assert!(parameters[2].is_param_array && parameters[2].is_array);
}

#[test]
fn return_types_and_fixed_length_types_are_captured() {
    let tokens = lex("Function F(name As String * 10) As Collection\r\nEnd Function\r\n");
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { return_type_text: Some(text), .. } if text == "Collection")));
    let parameters: Vec<_> = module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Procedure { parameters, .. } => Some(parameters.clone()),
            _ => None,
        })
        .next()
        .unwrap_or_default();
    assert_eq!(parameters[0].type_text.as_deref(), Some("String * 10"));
}

#[test]
fn procedure_body_spans_cover_the_scope() {
    let tokens = lex("Sub Main()\r\n  x = 1\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, start_line: 1, end_line: 3, .. } if name == "Main")));
}

#[test]
fn local_type_text_is_captured_for_hover() {
    let tokens = lex("Sub Main()\r\nDim count As Long\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.name == "count" && symbol.type_text.as_deref() == Some("Long"))
    );
}

#[test]
fn declares_record_names_not_prefixes() {
    let tokens = lex("Declare PtrSafe Function Beep Lib \"winmm\" (ByVal t As Long) As Long\r\n");
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Declare { name, signature_text, .. }
            if name == "Beep" && signature_text.starts_with("Function Beep"))));
}

#[test]
fn multi_declarator_dims_record_each_name() {
    let tokens = lex("Dim a, b As Long\r\n");
    let module = parse(&tokens);
    let names: Vec<_> = module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Variable {
                name, type_text, ..
            } => Some((name.clone(), type_text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[0].1, None); // untyped declarator stays Variant
    assert_eq!(names[1].1.as_deref(), Some("Long"));
}

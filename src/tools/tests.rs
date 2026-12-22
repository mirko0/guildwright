use super::*;

#[test]
fn every_tool_is_well_formed() {
    let mut names: Vec<_> = all().iter().map(|s| s.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all().len(), "names are unique");
    for spec in all() {
        let input = spec.input();
        assert_eq!(input["type"], "object", "{}", spec.name);
        assert_eq!(
            input["additionalProperties"], false,
            "{} accepts unknown fields",
            spec.name
        );
        assert!(
            !Value::Object(input).to_string().contains(r#""$ref":"#),
            "{} schema has references",
            spec.name
        );
    }
}

#[test]
fn secrets_are_removed() {
    let mut v = json!([{ "token": "x", "a": { "token": "y", "url": "https://discord.com/api/webhooks/1/x" }, "b": 1 }]);
    remove_secrets(&mut v);
    assert_eq!(
        v,
        json!([{ "a": { "url": "(webhook address removed)" }, "b": 1 }])
    );
}

#[test]
fn emoji_forms() {
    assert_eq!(emoji("🎉"), (None, "🎉".into()));
    assert_eq!(emoji("<:wave:123>"), (Some("123".into()), "wave".into()));
    assert_eq!(emoji("<a:wave:123>"), (Some("123".into()), "wave".into()));
    assert_eq!(emoji("wave:123"), (Some("123".into()), "wave".into()));
}

#[test]
fn administrator_is_never_accepted() {
    assert!(permission_bits(&["ADMINISTRATOR".into()]).is_err());
    assert!(permission_bits(&["administrator".into()]).is_err());
    assert!(permission_bits(&["NOPE".into()]).is_err());
    assert_eq!(
        permission_bits(&["Kick Members".into()]).unwrap(),
        perm::KICK_MEMBERS
    );
}

#[test]
fn misspelled_fields_are_refused() {
    let find = |v: Value| args::<Preview>(v).err().map(|e| e.to_string());
    let error = find(
        json!({ "server_id": "1", "changes": [{ "tool": "x", "arguments": {}, "extra": 1 }] }),
    );
    assert_eq!(
        error.unwrap(),
        "Wrong arguments: there is no field \"extra\"."
    );
    assert!(
        find(json!({ "server_id": "1", "changes": [{ "tool": "x", "arguments": { "any": 1 } }] }))
            .is_none()
    );
}

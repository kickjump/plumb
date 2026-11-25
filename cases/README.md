# Bundled cases

Add a case as `<slug>.json` and register it with `include_str!` in
`plumb_shared::case::BUNDLED_CASES`. The same list is available to offline
clients and seeds public cases at server startup. See
[the case schema](../plumb_shared/tests/case.schema.json).

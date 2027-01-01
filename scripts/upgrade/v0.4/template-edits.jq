# The edits a person made to a template's YAML when deploying it, from the saved history of v0.3, as
# server-side applies by `zeabur`. Used by 0008-template-edits.sh.
# Input: the record, then a List of the objects as they are now. Argument: $namespace.
def steps($doc; $pointer):
  reduce ($pointer | split("/")[1:][] | gsub("~1"; "/") | gsub("~0"; "~")) as $key ([];
    . as $at | . + [if ($doc | getpath($at) | type) == "array" then $key | tonumber else $key end]);
def patched($patch): reduce $patch[] as $o (.; steps(.; $o.path) as $p
  | if $o.op == "remove" then delpaths([$p]) elif $o.op == "test" then . else setpath($p; $o.value) end);
# A value pinned to what the template had is an edit too.
def unpinned($patch): reduce ($patch[] | select(.op == "replace")) as $o (.; steps(.; $o.path) as $p
  | if getpath($p) == $o.value and ($o.value | type | . != "object" and . != "array") then setpath($p; null) else . end);

def item($name): first((. // [])[] | select(.name == $name)) // null;
def by_name: type == "object" and any(keys[]; startswith("k:{\"name\":"));
def leaf: . == null or del(.["."]) == {};

# The fields of `$new` that differ from `$old`, as managedFields writes them. `$owned` says which maps
# and lists have fields of their own. Any other is one field.
def changed($old; $new; $live; $owned):
  if $old == $new or $new == null or $live == null then empty
  elif ($new | type) == "object" and ($owned | leaf | not) then
    [$new | keys[] as $k | {key: "f:\($k)", value: changed($old[$k]?; $new[$k]; $live[$k]?; $owned["f:\($k)"])}]
    | select(. != []) | from_entries
  elif ($new | type) == "array" and ($owned | by_name) then
    [$new[] | .name as $n | "k:\({name: $n} | tojson)" as $k
      | {key: $k, value: ({"f:name": {}} + changed($old | item($n); .; $live | item($n); $owned[$k]))}]
    | select(. != []) | from_entries
  else $owned // {} end;
# The values of now of `$fields`.
def values($fields): . as $live
  | if $fields | leaf then .
    elif type == "array" then
      [$fields | keys[] | select(startswith("k:")) as $k | ($k[2:] | fromjson) as $key
        | first($live[] | select(. as $item | all($key | to_entries[]; $item[.key] == .value)))
        | $key + values($fields[$k])]
    else
      [$fields | keys[] | select(startswith("f:")) as $k | {key: $k[2:], value: ($live[$k[2:]] | select(. != null) | values($fields[$k]))}]
      | from_entries
    end;
def has_fields($fields): . as $held
  | $held != null and all($fields | del(.["."]) | keys[]; . as $k | $held[$k] | has_fields($fields[$k]));

# The removed fields, as the annotation templates.zeabur.com/removed-fields has them.
def named: type == "array" and all(.[]; type == "object" and (.name | type) == "string");
def removed($old; $new):
  if $old == $new then empty
  elif $new == null then "field"
  elif ($old | type) == "object" and ($new | type) == "object" then
    [$old | keys[] as $k | {key: $k, value: removed($old[$k]; $new[$k])}] | select(. != []) | {keys: from_entries}
  elif ($old | named) and ($new | named) then
    [$old[] | .name as $n | {key: $n, value: removed(.; $new | item($n))}] | select(. != []) | {named: from_entries}
  else empty end;

"templates.zeabur.com/removed-fields" as $note
| .[0] as $record
| ([.[1] | (.items? // [.])[] | select(. != null) | {key: "\(.apiVersion)/\(.kind)/\(.metadata.name)", value: .}] | from_entries) as $objects
| [$record.overlay | to_entries[] | .key as $key | .value as $patch
    | $record.base.objects[$key] as $old | $objects[$key] as $live | select($live)
    | ($old | patched($patch)) as $new
    | ($live.metadata.managedFields // []) as $managers
    | (reduce $managers[].fieldsV1 as $f ({}; . * $f)) as $owned
    | (first($managers[] | select(.manager == "zeabur" and .operation == "Apply") | .fieldsV1) // {}) as $held
    | (first(changed($old | unpinned($patch); $new; $live; $owned)) // {}) as $fields
    | (first(removed($old; $new)) // null | if . then tojson else null end) as $gone
    | select($fields != {} or $gone)
    # An apply gives up what it leaves out, so it names what Zeabur applied before too.
    | (($held * $fields) as $all | if $all == {} then {} else $live | values($all) end)
      * {apiVersion: $old.apiVersion, kind: $old.kind, metadata: {name: $old.metadata.name, namespace: $namespace}}
      * (if $gone then {metadata: {annotations: {($note): $gone}}} else {} end)
    | {body: ., held: (($held | has_fields($fields)) and ($gone == null or $live.metadata.annotations[$note] == $gone))}]

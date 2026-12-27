(comment) @comment
(string) @string
(bytestring_literal) @string.special
(number) @constant.numeric.integer
[
  (ipv4_literal)
  (ipv6_literal)
  (prefix_literal)
  (range_literal)
  (mac_literal)
  (route_distinguisher)
] @constant.numeric

["{" "}" "(" ")" "[" "]"] @punctuation.bracket
["," ";" ":"] @punctuation.delimiter
[
  "=" "!=" "<" "<=" ">" ">=" "~" "!~"
  "!" "&&" "||" "&" "|" "+" "-" "*" "/" "%" "++"
  "." ".." "->" "?" (phrase_operator)
] @operator

"include" @keyword.control.import
["if" "then" "else" "case"] @keyword.control.conditional
["accept" "reject" "return"] @keyword.control.return
["filter" "function"] @keyword.function
[
  "attribute" "define" "protocol" "template" "table" "router" "id"
  "from" "to" "local" "role" "neighbor" "range" "port" "as" "onlink"
  "import" "export" "receive" "keep" "filtered" "limit" "action"
  "domain" "group" "thread" "attrs" "where" "debug" "route" "log"
  "base" "timeformat" "watchdog" "warning" "timeout"
] @keyword

[(bool_literal) "off"] @constant.builtin.boolean
[(all_clause) (none_clause) (empty_literal) "internal" "external" "dynamic"] @constant.builtin
[(table_type) (channel_type) (protocol_variant)] @type.builtin

(identifier) @variable
((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]*$"))

(define_declaration name: (identifier) @constant)
(protocol_declaration protocol_type: (identifier) @type.builtin)
(template_declaration template_type: (identifier) @type.builtin)
(protocol_declaration name: (identifier) @namespace)
(template_declaration name: (identifier) @namespace)
(table_declaration name: (identifier) @namespace)
(channel_table_statement table_name: (identifier) @namespace)
(thread_group_declaration name: (identifier) @namespace)
(function_declaration name: (identifier) @function)
(filter_declaration name: (identifier) @function)
(function_call name: [(identifier) "defined"] @function)
(parameter_list (identifier) @variable.parameter)
(member_expression member: (identifier) @variable.other.member)
(attribute_declaration name: (identifier) @variable.other.member)
(attribute_type (identifier) @type)
(return_annotation (identifier) @type)
(flow_component name: (identifier) @keyword)

((identifier) @variable.builtin
  (#any-of? @variable.builtin "net" "source" "dest" "gw" "preference" "bgp_path"
    "bgp_community" "bgp_local_pref" "bgp_med" "bgp_next_hop" "evpn_esi"))

((phrase_clause (identifier) @constant.builtin.boolean)
  (#any-of? @constant.builtin.boolean "yes" "no" "on" "off" "true" "false"))

((expression_statement (phrase_clause . (identifier) @keyword))
  (#any-of? @keyword "area" "cost" "interface" "default" "threads" "host" "prefix"))

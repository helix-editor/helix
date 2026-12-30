app [main!] {
# ^ @keyword.control
#   ^ @punctuation.bracket
#    ^^^^^ @variable
#         ^ @punctuation.bracket
    pf: platform "./platform/main.roc",
#   ^^ @namespace
#       ^^^^^^^^ @keyword.control
#                ^^^^^^^^^^^^^^^^^^^^^ @string.special.url
}

import pf.Stdout
#   ^^ @keyword.control.import
#      ^^ @namespace
#         ^^^^^^ @namespace

## Doc comment for add
# <- @comment.line.documentation

# Regular line comment
# <- @comment.line

add : I64, I64 -> I64
# ^ @function
#     ^^^ @type.builtin
#              ^^ @punctuation.delimiter
#                 ^^^ @type.builtin
add = |a, b| a + b
# ^ @function
#   ^ @operator
#     ^ @punctuation.bracket
#      ^ @variable.parameter
#         ^ @variable.parameter
#              ^ @operator

Color := [Red, Green, Blue].{
# ^^^ @type
#     ^^ @operator
#         ^^^ @type.enum.variant
    to_str : Color -> Str
    to_str = |c| {
#   ^^^^^^ @function
        match c {
#       ^^^^^ @keyword.control.conditional
            Red => "red"
#           ^^^ @constructor
#               ^^ @operator
#                  ^^^^^ @string
            Green | Blue => "other"
#           ^^^^^ @constructor
#                 ^ @operator
#                   ^^^^ @constructor
        }
    }
}

greeting : Str -> Str
greeting = |name| "Hello, ${name}!"
#                         ^^ @punctuation.special
#                           ^^^^ @variable.parameter
#                               ^ @punctuation.special

flag : Bool
flag = Bool.True
#      ^^^^ @namespace
#           ^^^^ @constant.builtin.boolean

numbers = [42, 3.14, 0xff]
#          ^^ @constant.numeric.integer
#              ^^^^ @constant.numeric.float
#                    ^^^^ @constant.numeric.integer

main! : {} => {}
main! = |_| {
#       ^ @punctuation.bracket
#        ^ @variable.builtin
    var $count = 0
#   ^^^ @keyword.control
    for item in [1, 2, 3] {
#   ^^^ @keyword.control.repeat
#            ^^ @keyword.control
        $count = $count + item
    }
    if $count > 0 {
#   ^^ @keyword.control.conditional
        Stdout.line!(greeting("Roc"))
#       ^^^^^^ @namespace
#              ^^^^^ @function
    } else {
#     ^^^^ @keyword.control.conditional
        crash "unreachable"
#       ^^^^^ @keyword.control.exception
    }
}

expect add(1, 2) == 3
# <- @keyword.control

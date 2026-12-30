app [main!] {
    pf: platform "./platform/main.roc",
}

import pf.Stdout

add : I64, I64 -> I64
add = |a, b| {
    sum = a + b
    sum
}

double : I64 -> I64
double = |x|
    x * 2

describe : [Red, Green, Blue] -> Str
describe = |color| {
    match color {
        Red =>
            "red"
        Green => "green"
        Blue => "blue"
    }
}

classify : I64 -> Str
classify = |n| {
    if n > 0 {
        "positive"
    } else if n < 0 {
        "negative"
    } else {
        "zero"
    }
}

sum_list : List(I64) -> I64
sum_list = |nums| {
    var $total = 0
    for n in nums {
        $total = $total + n
    }
    while $total < 0 {
        $total = $total + 1
    }
    $total
}

record_example = {
    name: "Roc",
    items: [
        1,
        2,
        3,
    ],
}

multiline : Str
multiline =
    \\line one
    \\  indented line two
    \\line three

Animal := [Dog(Str), Cat(Str)].{
    is_eq = |a, b| {
        match (a, b) {
            (Dog(x), Dog(y)) => x == y
            (Cat(x), Cat(y)) => x == y
            _ => Bool.False
        }
    }
}

expect {
    add(1, 2) == 3
}

incomplete = |x| {
#                 ^ 4 eof
    x + 1
}

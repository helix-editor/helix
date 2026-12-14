#!/usr/bin/env bats

@test "runs a command" {
# ^ @keyword.function
#      ^ @string
  run my_cmd
# ^ @function.builtin
  [ "$status" -eq 0 ]
#      ^ @variable.builtin
  echo "$BATS_TEST_TMPDIR"
#          ^ @variable.builtin
}

setup() {
# ^ @function.builtin
  load test_helper
# ^ @function.builtin
}

marked() { # @test
# ^ @function
#          ^ @comment
#            ^ @keyword.function
  true
}

@test unquoted name { true; }
# ^ @keyword.function
#     ^ @string

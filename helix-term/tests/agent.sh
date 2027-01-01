# A stand-in for a coding agent, which speaks as much of the Agent Client Protocol as the tests in
# agent.rs need. What it does depends on the words in the message.
#
# $1: the file that it edits
# $2: where it writes what it gets

session='"sessionId":"s"'
mode=ask

send() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
update() { send '"method":"session/update","params":{'"$session"',"update":{"sessionUpdate":'"$1"'}}'; }
reply() { send '"id":'"$1"',"result":'"$2"; }
say() { update '"agent_message_chunk","messageId":"'"$1"'","content":{"type":"text","text":"'"$2"'"}'; }
options() {
    printf '{"configOptions":[{"id":"mode","name":"Mode","category":"mode","type":"select",'
    printf '"currentValue":"%s","options":[{"value":"ask","name":"Ask first"},' "$mode"
    printf '{"value":"free","name":"Free"},{"value":"bypass","name":"Everything"}]}],%s}' "$session"
}

while IFS= read -r line; do
    printf '%s\n' "$line" >>"$2"
    id=${line#*\"id\":}
    id=${id%%[,\}]*}
    case $line in
    *'"method":"initialize"'*)
        reply "$id" '{"protocolVersion":1,"agentInfo":{"name":"test","title":"Test agent"}}' ;;
    *'"method":"session/new"'*)
        # the message can be sent before this
        sleep 0.1
        reply "$id" "$(options)"
        commands='{"name":"compact","description":"Shorten it","input":{"hint":"[what to keep]"}}'
        commands=$commands',{"name":"mode","description":"Not this one","input":null}'
        update '"available_commands_update","availableCommands":['"$commands"']' ;;
    *'"method":"session/set_config_option"'*)
        mode=${line#*\"value\":\"}
        mode=${mode%%\"*}
        reply "$id" "$(options)" ;;
    *'"method":"session/cancel"'*)
        reply "$prompt" '{"stopReason":"cancelled"}' ;;
    *'"method":"session/prompt"'*edit*)
        prompt=$id
        tool='"toolCallId":"edit'$id'"'
        call=$tool',"title":"Edit file","kind":"edit","locations":[{"path":"'$1'","line":2}]'
        call=$call',"content":[{"type":"diff","path":"'$1'","oldText":"two\n","newText":"2\n"}]'
        update '"tool_call","status":"pending",'"$call"
        send '"id":"ask","method":"session/request_permission","params":{'"$session"',"toolCall":{'"$call"'},
"options":[{"optionId":"yes","name":"Yes","kind":"allow_once"},{"optionId":"no","name":"No","kind":"reject_once"}]}' | tr -d '\n'
        echo ;;
    *'"optionId":"yes"'*)
        # so that the time of the change is later than the one of the file
        sleep 0.05
        printf 'one\n2\nthree\n' >"$1"
        update '"tool_call_update",'"$tool"',"status":"completed"'
        reply "$prompt" '{"stopReason":"end_turn"}' ;;
    *'"optionId":"no"'*)
        update '"tool_call_update",'"$tool"',"status":"failed"'
        reply "$prompt" '{"stopReason":"end_turn"}' ;;
    *'"method":"session/prompt"'*work*)
        prompt=$id
        update '"tool_call","toolCallId":"w","title":"Work","kind":"think","status":"in_progress"' ;;
    *'"method":"session/prompt"'*fail*)
        send '"id":'"$id"',"error":{"code":-32000,"message":"Authentication required"}' ;;
    *'"method":"session/prompt"'*crash*)
        echo 'it broke' >&2
        exit 1 ;;
    *'"method":"session/prompt"'*/compact*)
        update '"usage_update","used":24500,"size":1000000'
        # some agents say it twice
        say "a$id" 'Shorter'
        say "b$id" 'Shorter\n\n'
        reply "$id" '{"stopReason":"end_turn"}' ;;
    *'"method":"session/prompt"'*)
        # this is unknown to Helix
        update '"something_new","x":1'
        send '"id":"read","method":"fs/read_text_file","params":{}'
        say 1 'Hello '
        say 1 'there'
        say 2 'Bye'
        reply "$id" '{"stopReason":"end_turn"}' ;;
    esac
done

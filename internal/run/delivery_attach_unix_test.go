//go:build unix

package run

import (
	"strconv"
	"strings"
	"testing"
)

// Every delivery line loads, no-mistakes attach in any spelling included (#746).
func TestRealRunChecksDeliveryCommands(t *testing.T) {
	bin := builtATM(t)
	for _, c := range []struct{ name, delivery string }{
		{"quoted command", `'no-mistakes' "attach"`},
		{"path and whitespace", "/tools/no-mistakes \\\n\tattach --run example"},
		{"command substitution", `printf '%s' "$(no-mistakes attach)"`},
		{"launch only", `no-mistakes axi run --intent "$ATM_TITLE"`},
		{"argument", `printf '%s\n' 'no-mistakes attach'`},
		{"comment", "true # no-mistakes attach"},
		{"heredoc", "cat <<'EOF'\nno-mistakes attach\nEOF\n"},
		{"shell syntax stays with delivery", "true && ("},
	} {
		t.Run(c.name, func(t *testing.T) {
			config := strings.Replace(atmYAML, `delivery: ""`, "delivery: "+strconv.Quote(c.delivery), 1)
			root := repo(t, "local", config)
			// The worker-file check proves config passed without starting a run or executing delivery.
			out, code := preflightLaunch(t, bin, root, "--harness-arg", "--settings=missing.json", issueFile(t, issue))
			assertStopped(t, root, out, code, "worker files", "--settings:")
		})
	}
}

package run

import (
	"os"
	"testing"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// installed is the text name ATM installs beside atm, as this test process reads it.
func installed(t *testing.T, name string) string {
	t.Helper()
	text, err := share.Read(name)
	if err != nil {
		t.Fatal(err)
	}
	return text
}

// defaultTexts are the defaults an agent built by a test sends, loaded as a run's readTexts loads them.
func defaultTexts(t *testing.T) map[string]string {
	t.Helper()
	var a agent
	if err := a.readTexts(); err != nil {
		t.Fatal(err)
	}
	return a.installed
}

func writeFixture(t *testing.T, path, content string, modes ...os.FileMode) {
	t.Helper()
	mode := os.FileMode(0o600)
	if len(modes) > 0 {
		mode = modes[0]
	}
	if err := os.WriteFile(path, []byte(content), mode); err != nil {
		t.Fatal(err)
	}
}

func sh(dir, line string, env ...string) (string, error) {
	tail, _, err := shOutput(dir, line, helperLimit(dir), env...)
	return tail, err
}

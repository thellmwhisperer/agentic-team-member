package tui

import (
	"reflect"
	"strings"
	"testing"

	"github.com/charmbracelet/x/ansi"
)

func TestWrapMarkdownNoOrphanRow(t *testing.T) {
	cases := []struct {
		in    string
		width int
		want  []string
	}{
		{"aaaa bbbb", 4, []string{"aaaa", "bbbb"}},
		{"go test ./internal/run -run TestX", 10, []string{"go test", "./internal", "/run -run", " TestX"}},
		{"    indented code here", 12, nil},
	}
	for _, c := range cases {
		rows := strings.Split(wrapMarkdown(c.in, c.width), "\n")
		for _, r := range rows {
			if ansi.StringWidth(r) > c.width {
				t.Errorf("%q width %d: row %q too wide", c.in, c.width, r)
			}
		}
		if c.want != nil && strings.Join(rows, "|") != strings.Join(c.want, "|") {
			t.Errorf("%q width %d: got %q want %q", c.in, c.width, rows, c.want)
		}
		if c.want == nil && !strings.HasPrefix(rows[0], "    ") {
			t.Errorf("%q lost indentation: %q", c.in, rows)
		}
	}
}

func TestAgentBoxCodeLineWrapsWithoutOrphanRow(t *testing.T) {
	a, b, c := strings.Repeat("a", 20), strings.Repeat("b", 12), strings.Repeat("c", 13)
	_, lines := agentBoxSays(t, 32, "`"+a+" "+b+" "+c+"`")
	want := []string{"✎ " + a, b + " " + c}
	if !reflect.DeepEqual(lines, want) {
		t.Fatalf("lines %q, want %q", lines, want)
	}
}

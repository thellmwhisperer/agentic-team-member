package run

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// Issue is what the run fixes. Number is set only when it came from GitHub.
type Issue struct {
	Number int
	Title  string
	Body   string
	Text   string // the whole issue, title and body: a file's content
}

// readIssue reads arg, a file or, when it is a number, an issue of the GitHub repository repo.
func readIssue(arg, repo string) (Issue, error) {
	if n, err := strconv.Atoi(arg); err == nil {
		return fromGitHub(n, repo)
	}
	b, err := os.ReadFile(arg)
	if err != nil {
		return Issue{}, fmt.Errorf("issue: %w", err)
	}
	title, body, _ := strings.Cut(string(b), "\n")
	return parse(Issue{Title: strings.TrimLeft(strings.TrimSpace(title), "#"), Body: body, Text: string(b)})
}

func fromGitHub(n int, repo string) (Issue, error) {
	if repo == "" {
		return Issue{}, fmt.Errorf("issue %d: origin is not a GitHub repository", n)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, "gh", "issue", "view", strconv.Itoa(n), "--repo", repo, "--json", "title,body")
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		return Issue{}, fmt.Errorf("gh issue view %d: %w: %s", n, err, strings.TrimSpace(stderr.String()))
	}
	var data struct{ Title, Body string }
	if err := json.Unmarshal(out, &data); err != nil {
		return Issue{}, fmt.Errorf("gh issue view %d returned no JSON: %w", n, err)
	}
	tmpl, err := share.Read("issue.md.tmpl")
	var text string
	if err == nil {
		text, err = renderBrief(tmpl, data)
	}
	if err != nil {
		return Issue{}, fmt.Errorf("issue %d: %w", n, err)
	}
	return parse(Issue{Number: n, Title: data.Title, Body: data.Body, Text: text})
}

// parse trims the issue and checks that it has a title and body.
func parse(i Issue) (Issue, error) {
	i.Title, i.Body = strings.TrimSpace(i.Title), strings.TrimSpace(i.Body)
	switch {
	case i.Title == "":
		return i, errors.New("issue: empty title")
	case i.Body == "":
		return i, errors.New("issue: empty body")
	}
	return i, nil
}

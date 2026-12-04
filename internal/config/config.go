// Package config is ATM's configuration in layers, each overriding the one before (#150 point 5): the
// built-in and installed defaults, ~/.config/atm/config.yaml, the repository's .atm.yaml, then the flags of one run.
package config

import (
	"bytes"
	"cmp"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"maps"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strings"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
	"gopkg.in/yaml.v3"
)

// Agent is the agent selection shared by configuration layers. Empty model or effort: the harness's default.
// Set is the key=value pairs of atm run --set, which win over every file for one run.
type Agent struct {
	Harness string   `yaml:"harness"`
	Model   string   `yaml:"model"`
	Effort  string   `yaml:"effort"`
	Set     []string `yaml:"-"`

	// ModelOrEffortSet distinguishes an explicit empty flag from an omitted flag.
	ModelOrEffortSet bool `yaml:"-" json:"-"`
}

// withFlags applies the run's selection. An explicit ACP harness takes only the flag values.
func (a Agent) withFlags(flags Agent) Agent {
	a.Harness = cmp.Or(flags.Harness, a.Harness)
	if _, explicitACP := ACP[flags.Harness]; explicitACP {
		a.Model, a.Effort = "", ""
	}
	a.Model, a.Effort = cmp.Or(flags.Model, a.Model), cmp.Or(flags.Effort, a.Effort)
	return a
}

// Policy holds the optional settings shared by the installed defaults, machine and repository.
type Policy struct {
	Decisions Decisions     `yaml:"decisions"`
	Harnesses HarnessPolicy `yaml:"harnesses"`
	Sandbox   struct {
		RestrictWrites writeScope `yaml:"write_allowed"`
		From           string     `yaml:"-"`
	} `yaml:"sandbox"`
	DeliveryRules Delivery      `yaml:"delivery"`
	Checks        Checks        `yaml:"checks"`
	PonytailRules PonytailRules `yaml:"ponytail"`
}

// Delivery is how a run commits and delivers its work. In .atm.yaml a scalar is its command alone.
type Delivery struct {
	Command                 string      `yaml:"command"`        // .atm.yaml's only: Config.Delivery
	Branch                  string      `yaml:"branch"`         // {slug40}: the title's, {time}: the clone's
	CommitMessage           string      `yaml:"commit_message"` // {title}: the issue's
	RunHooks                commitHooks `yaml:"commit_hooks"`
	AgentMayCommit          bool        `yaml:"agent_may_commit"`
	ChecksMayCommit         bool        `yaml:"checks_may_commit"`
	AllowedAuthors          []string    `yaml:"allowed_authors"` // "repository": its git identity
	RefuseLocalhostIdentity bool        `yaml:"refuse_localhost_identity"`
}

// BuiltInDelivery is the delivery area when no file sets it.
func BuiltInDelivery() Delivery {
	return Delivery{Branch: "atm/{slug40}-{time}", CommitMessage: "chore: {title}",
		AllowedAuthors: []string{"repository"}, RefuseLocalhostIdentity: true}
}

func (d *Delivery) UnmarshalYAML(node *yaml.Node) error {
	if node.Kind == yaml.ScalarNode {
		return node.Decode(&d.Command)
	}
	b, _ := yaml.Marshal(node) // Nodes decoded from YAML can be marshalled back to YAML.
	dec := yaml.NewDecoder(bytes.NewReader(b))
	dec.KnownFields(true) // node.Decode would not refuse an unknown key
	type rules Delivery
	return dec.Decode((*rules)(d))
}

type commitHooks bool // true: run

func (h *commitHooks) UnmarshalYAML(node *yaml.Node) error {
	if node.Kind != yaml.ScalarNode || node.Value != "skip" && node.Value != "run" {
		return errors.New("delivery.commit_hooks: want skip or run")
	}
	*h = node.Value == "run"
	return nil
}

// Checks is how a change is judged green, before the run and after it. Each layer sets only the keys it names.
type Checks struct {
	Order          []string          `yaml:"order"`             // the rows Checks runs, in this order
	StopOnFirstRed bool              `yaml:"stop_on_first_red"` // no row runs after a red one
	Extra          map[string]string `yaml:"extra"`             // named commands, rows after order's

	RequireChange       bool     `yaml:"require_change"`   // an empty diff fails Checks
	GuardTestCount      bool     `yaml:"guard_test_count"` // a changed test file may not lose tests
	TestCountLanguages  []string `yaml:"test_count_languages"`
	RemovalPhrases      []string `yaml:"removal_phrases"` // what, before a test's name, lets the issue remove it
	RequireTestFile     bool     `yaml:"require_test_file"`
	FailureTailLines    int      `yaml:"failure_tail_lines"`
	AgentTailLines      int      `yaml:"agent_tail_lines"`
	RestoreIgnoredFiles bool     `yaml:"restore_ignored_files"`
	CoverageEnv         string   `yaml:"coverage_env"` // e2e, always or never
	Preflight           []string `yaml:"preflight"`
	BaseGreenWorkflows  []string `yaml:"base_green_workflows"` // none: every workflow
}

// The installed defaults start from today's checks, so a defaults file without a checks key gets them.
func init() { defaults.Checks = DefaultChecks() }

// DefaultChecks is today's checks, which any layer overrides.
func DefaultChecks() Checks {
	var removals []string
	for _, verb := range []string{"remove", "delete"} {
		for _, rest := range []string{"", " the", " test", " the test", " subtest", " the subtest"} {
			removals = append(removals, verb+rest)
		}
	}
	return Checks{Order: []string{"test", "e2e", "typecheck", "lint"}, StopOnFirstRed: true, RequireChange: true,
		GuardTestCount: true, TestCountLanguages: []string{"go"}, RemovalPhrases: removals, RequireTestFile: true,
		FailureTailLines: 60, AgentTailLines: 20, RestoreIgnoredFiles: true, CoverageEnv: "e2e",
		Preflight: []string{"base_green", "worker_files", "delivery", "compile"}}
}

// invalid is why k's values cannot run, nil when they can.
func (k Checks) invalid() error {
	commands := []string{"install", "test", "e2e", "typecheck", "lint"}
	for _, rule := range []struct {
		key        string
		values, ok []string
	}{
		{"order", k.Order, slices.Concat(commands[1:], slices.Sorted(maps.Keys(k.Extra)))},
		{"test_count_languages", k.TestCountLanguages, []string{"go"}},
		{"coverage_env", []string{k.CoverageEnv}, []string{"e2e", "always", "never"}},
		{"preflight", k.Preflight, []string{"base_green", "worker_files", "delivery", "compile"}},
	} {
		for _, v := range rule.values {
			if !slices.Contains(rule.ok, v) {
				return fmt.Errorf("checks.%s: %q: want one of [%s]", rule.key, v, strings.Join(rule.ok, ", "))
			}
		}
	}
	for name := range k.Extra {
		if slices.Contains(commands, name) {
			return fmt.Errorf("checks.extra: %s is a command of .atm.yaml: give it another name", name)
		}
	}
	if k.FailureTailLines < 0 || k.AgentTailLines < 0 {
		return errors.New("checks: failure_tail_lines and agent_tail_lines want 0 or more")
	}
	return nil
}

// PonytailRules is the ponytail area: what counts as a valid ponytail cut, and where it leaves its record. In
// .atm.yaml the key may instead be true or false, whether ponytail runs at all.
type PonytailRules struct {
	RequireShorterDiff bool     `yaml:"require_shorter_diff"`
	RequireFinding     bool     `yaml:"require_finding"`
	MayAddFiles        bool     `yaml:"may_add_files"`
	MayDeleteFiles     bool     `yaml:"may_delete_files"`
	Families           []string `yaml:"families"`       // the slop families a finding may name
	MaxRechecks        uint     `yaml:"max_rechecks"`   // the checks run again at most this many times per cut file
	TombstonesDir      string   `yaml:"tombstones_dir"` // repository-relative
	CommitMessage      string   `yaml:"commit_message"` // {n} is the number of cuts; it also recognises the commit
	runs               *bool    // the true or false .atm.yaml gave instead
}

// DefaultPonytailRules is the ponytail area when no file sets it.
func DefaultPonytailRules() PonytailRules {
	return PonytailRules{RequireShorterDiff: true, RequireFinding: true, Families: []string{"agent_artifact_in_repo",
		"documented_as_convention", "environment_layout_coupling", "format_churn", "inline_foreign_language",
		"mock_heavy_test", "runtime_dependency", "self_validating_test", "speculative_feature", "speculative_hardening",
		"subprocess_foreign_interpreter", "test_weakening"}, MaxRechecks: 2, TombstonesDir: ".slop/tombstones",
		CommitMessage: "ponytail: {n} cuts"}
}

type ponytailRules PonytailRules

func (p *PonytailRules) UnmarshalYAML(node *yaml.Node) error {
	if node.Kind == yaml.ScalarNode {
		var on bool
		p.runs = &on
		return node.Decode(&on)
	}
	fields := reflect.VisibleFields(reflect.TypeFor[ponytailRules]())
	for n := 0; n+1 < len(node.Content); n += 2 {
		if key := node.Content[n]; !slices.ContainsFunc(fields, func(f reflect.StructField) bool {
			return f.Tag.Get("yaml") == key.Value
		}) {
			return fmt.Errorf("line %d: ponytail has no key %s", key.Line, key.Value)
		}
	}
	return node.Decode((*ponytailRules)(p))
}

// HarnessPolicy uses a field per harness so YAML layers can replace args or env independently.
type HarnessPolicy struct {
	Claude, Codex, Opencode, Cursor, Antigravity, Pi, Hermes HarnessOptions
	ACPPermissions                                           string `yaml:"acp_permissions"`
}

// HarnessOptions are the arguments and environment entries supplied by policy, before per-run flags.
type HarnessOptions struct {
	Args []string `yaml:"args"`
	Env  []string `yaml:"env"`
}

func (h HarnessPolicy) For(name string) HarnessOptions {
	return map[string]HarnessOptions{"claude": h.Claude, "codex": h.Codex, "opencode": h.Opencode,
		"cursor": h.Cursor, "antigravity": h.Antigravity, "pi": h.Pi, "hermes": h.Hermes}[name]
}

type writeScope bool

func (w *writeScope) UnmarshalYAML(node *yaml.Node) error {
	if node.Kind == yaml.ScalarNode && node.Value == "any" {
		*w = false
		return nil
	}
	var dirs []string
	if node.Decode(&dirs) != nil || len(dirs) != 2 ||
		!slices.Contains(dirs, "clone") || !slices.Contains(dirs, "scratch") {
		return errors.New("sandbox.write_allowed: want any or [clone, scratch]")
	}
	*w = true
	return nil
}

// Config is the repository configuration. Nothing in it is per language: the repository declares its commands.
type Config struct {
	Agent        `yaml:",inline"`
	Policy       `yaml:",inline"`
	Limits       Limits   `yaml:"limits"`
	Install      string   `yaml:"install"`
	Test         string   `yaml:"test"`
	E2E          string   `yaml:"e2e"`
	Compile      string   `yaml:"compile"` // optional: preflight runs it on the base tree; non-zero stops the launch
	Typecheck    string   `yaml:"typecheck"`
	Lint         string   `yaml:"lint"`
	TestPatterns []string `yaml:"test_patterns"`
	DocsPatterns []string `yaml:"docs_patterns"`
	Delivery     string   `yaml:"-"` // DeliveryRules.Command, which only .atm.yaml sets
	Ponytail     bool     `yaml:"-"` // .atm.yaml's ponytail: true or false, true by default
	// Retired keys: a .atm.yaml that still has them loads, and they limit nothing.
	RetiredAgentTimeout any `yaml:"agent_timeout"`
	RetiredCheckTimeout any `yaml:"check_timeout"`
	RetiredTestFile     any `yaml:"test_file"`
}

type projectBase struct {
	BaseRef string `yaml:"base_ref"`
}

type projectConfig struct {
	*Config     `yaml:",inline"`
	projectBase `yaml:",inline"`
}

// ACP is the agents ATM speaks ACP with, by harness, and the error when a model or effort is configured.
var ACP = map[string]struct {
	Unset string
}{
	"hermes": {"hermes takes model and effort from its own config; unset them in .atm.yaml"},
}

// required is every key .atm.yaml must declare; an empty value is a deliberate "none".
var required = []string{"install", "test", "typecheck", "lint", "test_patterns", "docs_patterns", "delivery"}

// machine is ~/.config/atm/config.yaml: policy, agent, screen and repository fallbacks. Other keys land in Unknown.
type machine struct {
	Policy                 `yaml:",inline"`
	Harness, Model, Effort string
	Screen                 string
	RepositoryOverrides    map[string]yaml.Node `yaml:"repository_overrides"`
	Unknown                map[string]any       `yaml:",inline"`
}

// readMachine decodes home's config.yaml over the inherited policy. A project key there is an error;
// any other unknown key is ignored and named once on stderr, so a retired key never breaks a machine.
func readMachine(home string, inherited Policy) (machine, error) {
	m := machine{Policy: inherited, Harness: "claude"}
	path := filepath.Join(home, ".config", "atm", "config.yaml")
	keys, err := decode(path, &m)
	if err != nil {
		return m, err
	}
	if _, set := keys["screen"]; set && m.Screen != "close" && m.Screen != "keep" {
		return m, fmt.Errorf("%s: screen %q: want close or keep", path, m.Screen)
	}
	for _, k := range slices.Sorted(maps.Keys(m.Unknown)) {
		if slices.Contains(required, k) || k == "agent_timeout" || k == "check_timeout" {
			return m, fmt.Errorf("%s: %s is a project key: put it in .atm.yaml", path, k)
		}
		fmt.Fprintln(os.Stderr, "config: ignored key", k)
	}
	m.Sandbox.From = writeSource(keys, path, m.Sandbox.From)
	return m, commandError(path, m.Policy)
}

// commandError refuses the delivery command in path, a file before .atm.yaml, which decoded p.
func commandError(path string, p Policy) error {
	if p.DeliveryRules.Command != "" {
		return fmt.Errorf("%s: delivery.command is a project key: put it in .atm.yaml", path)
	}
	return nil
}

// KeepScreen says whether home's machine config keeps the screen open after the run and gate end.
func KeepScreen(home string) (bool, error) {
	m, err := readMachine(home, Policy{})
	return m.Screen == "keep", err
}

// Load is the defaults, overridden by home's .config/atm/config.yaml, root's .atm.yaml and the non-empty
// fields of flags.
func Load(root, home string, flags Agent) (Config, error) {
	project := filepath.Join(root, ".atm.yaml")
	if _, err := os.Stat(project); errors.Is(err, fs.ErrNotExist) {
		return MachineRepo(root, home, flags)
	}
	return load(project, home, flags, func(c *Config, _ machine) (map[string]any, error) {
		return decode(project, &projectConfig{Config: c})
	})
}

// Parse is Load with b as .atm.yaml, which project names.
func Parse(project string, b []byte, home string, flags Agent) (Config, error) {
	return load(project, home, flags, func(c *Config, _ machine) (map[string]any, error) {
		return decodeBytes(project, b, &projectConfig{Config: c})
	})
}

// ProjectBaseRef reads only the branch selection from the remote default branch's .atm.yaml.
func ProjectBaseRef(path string, b []byte) (string, error) {
	var p projectBase
	if err := yaml.Unmarshal(b, &p); err != nil {
		return "", fmt.Errorf("%s: %w", path, err)
	}
	return p.BaseRef, nil
}

var originRepository = regexp.MustCompile(`[:/]([^/:]+/[^/]+?)(?:\.git)?/?$`)

// MachineRepo loads origin's owner/name entry from the machine's repository_overrides when no project file exists.
func MachineRepo(root, home string, flags Agent) (Config, error) {
	path := filepath.Join(home, ".config", "atm", "config.yaml")
	origin, _ := exec.Command("git", "-C", root, "remote", "get-url", "origin").Output()
	key := ""
	if match := originRepository.FindStringSubmatch(strings.TrimSpace(string(origin))); match != nil {
		key = match[1]
	}
	project := path + " repository_overrides." + key
	return load(project, home, flags, func(c *Config, m machine) (map[string]any, error) {
		if key == "" {
			return nil, fmt.Errorf("config incomplete: no .atm.yaml, and origin names no owner/name "+
				"to look up in %s repository_overrides", path)
		}
		node, ok := m.RepositoryOverrides[key]
		if !ok {
			return nil, fmt.Errorf("config incomplete: no .atm.yaml, and %s has no repository_overrides entry for %s",
				path, key)
		}
		b, _ := yaml.Marshal(node) // Nodes decoded from YAML can be marshalled back to YAML.
		return decodeBytes(project, b, c)
	})
}

// load is Load with .atm.yaml, which project names, decoded over its argument by decodeProject.
func load(project, home string, flags Agent,
	decodeProject func(*Config, machine) (map[string]any, error)) (Config, error) {
	c := Config{Policy: defaults.Policy, Ponytail: true}
	shipped, err := decodeHarnessDefaults(&c.Policy)
	if err != nil {
		return c, err
	}
	p, installed, defaults, err := readDefaultsKeys()
	if err == nil {
		err = commandError(defaults, p.Policy)
	}
	if err != nil {
		return c, err
	}
	// The installed file wins over the shipped harness defaults, so decode it again over them.
	view := installedPolicy{Policy: c.Policy, Limits: p.Limits}
	if _, err := decode(defaults, &view); err != nil {
		return c, err
	}
	view.Sandbox.From = p.Sandbox.From
	c.Policy, c.Limits = view.Policy, view.Limits
	m, err := readMachine(home, c.Policy)
	if err != nil {
		return Config{}, err
	}
	c.Policy, c.Agent = m.Policy, Agent{Harness: m.Harness, Model: m.Model, Effort: m.Effort}
	c.PonytailRules.runs = nil // whether ponytail runs is .atm.yaml's alone
	keys, err := decodeProject(&c, m)
	if err != nil {
		return c, err
	}
	c.takeRuns()
	c.Sandbox.From = writeSource(keys, project, c.Sandbox.From)
	for _, set := range flags.Set {
		view := installedPolicy{Policy: c.Policy, Limits: c.Limits}
		if err := override(&view, installed, shipped, defaults, set); err != nil {
			return c, err
		}
		c.Policy, c.Limits = view.Policy, view.Limits
	}
	if err := c.Limits.validate(project); err != nil {
		return c, err
	}
	if err := c.Decisions.validate(project); err != nil {
		return c, err
	}
	if err := requiredError(project, keys); err != nil {
		return c, err
	}
	if err := c.Checks.invalid(); err != nil {
		return c, err
	}
	c.Delivery = c.DeliveryRules.Command
	c.Agent = c.withFlags(flags)
	return c, harnessError(c.Agent, c.Harnesses.ACPPermissions, flags.ModelOrEffortSet)
}

// takeRuns moves into c.Ponytail the true or false .atm.yaml gave its ponytail key, if it gave one.
func (c *Config) takeRuns() {
	if runs := c.PonytailRules.runs; runs != nil {
		c.Ponytail, c.PonytailRules.runs = *runs, nil
	}
}

// requiredError names the required keys that keys, the project's, lacks.
func requiredError(project string, keys map[string]any) error {
	var missing []string
	for _, k := range required {
		if _, ok := keys[k]; !ok {
			missing = append(missing, k)
		}
	}
	if len(missing) > 0 {
		return fmt.Errorf("config incomplete: %s lacks %s", project, strings.Join(missing, ", "))
	}
	return nil
}

// decodeHarnessDefaults decodes the shipped harness-defaults.yaml over p and returns its keys. The shipped harness
// defaults also cover installations whose preserved defaults.yaml predates them.
func decodeHarnessDefaults(p *Policy) (map[string]any, error) {
	text, err := share.Read("harness-defaults.yaml")
	if err != nil {
		return nil, err
	}
	dir, _ := share.Dir()
	return decodeBytes(filepath.Join(dir, "harness-defaults.yaml"), []byte(text), p)
}

// override decodes set, key=value with a dotted key, over p. The key must be in the installed or shipped defaults;
// the value is YAML, as it would follow the key in a file.
func override(p *installedPolicy, installed, shipped map[string]any, path, set string) error {
	key, value, _ := strings.Cut(set, "=")
	parts := strings.Split(key, ".")
	if !hasKey(installed, parts) && !hasKey(shipped, parts) {
		return fmt.Errorf("--set %s: %s has no key %s", key, path, key)
	}
	doc := "{" + strings.ReplaceAll(key, ".", ": {") + ": " + value + strings.Repeat("}", strings.Count(key, ".")+1)
	keys, err := decodeBytes("--set "+set, []byte(doc), p)
	if err == nil && p.PonytailRules.runs != nil {
		return fmt.Errorf("--set %s: %s is an area of %s: set one of its keys", key, key, path)
	}
	p.Sandbox.From = writeSource(keys, "--set "+set, p.Sandbox.From)
	return err
}

func hasKey(node map[string]any, parts []string) bool {
	for _, part := range parts {
		next, found := node[part]
		if !found {
			return false
		}
		node, _ = next.(map[string]any)
	}
	return true
}

// writeSource is file when its keys set sandbox.write_allowed, else from.
func writeSource(keys map[string]any, file, from string) string {
	if sandbox, ok := keys["sandbox"].(map[string]any); ok && sandbox["write_allowed"] != nil {
		return file
	}
	return from
}

// harnessError is why a's harness cannot run as a sets it, nil when it can.
func harnessError(a Agent, permissions string, modelOrEffortSet bool) error {
	switch permissions {
	case "", "by_path", "allow_once", "allow_always", "reject_once", "reject_always":
	default:
		return fmt.Errorf("harnesses.acp_permissions %q: want by_path, allow_once, allow_always, "+
			"reject_once or reject_always", permissions)
	}
	acp, isACP := ACP[a.Harness]
	switch {
	case !slices.Contains([]string{"claude", "codex", "opencode", "pi", "cursor", "antigravity"}, a.Harness) && !isACP:
		return fmt.Errorf("harness %q unknown, want claude, codex, opencode, pi, cursor, antigravity or hermes", a.Harness)
	case isACP && (modelOrEffortSet || a.Model != "" || a.Effort != ""):
		return errors.New(acp.Unset)
	case a.Harness == "cursor" && a.Effort != "":
		return fmt.Errorf("cursor has no effort flag: put it in the model, as '<model>[effort=%s]'", a.Effort)
	case a.Harness == "opencode" && a.Effort != "" && a.Model == "":
		return fmt.Errorf("opencode sets effort through the model: use '<provider/model>#%s'", a.Effort)
	}
	return nil
}

// decode decodes the file at path, if any, over v and returns its top-level keys. A key v lacks is an error.
func decode(path string, v any) (map[string]any, error) {
	b, err := os.ReadFile(path)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return decodeBytes(path, b, v)
}

// decodeBytes is decode with b as the file at path.
func decodeBytes(path string, b []byte, v any) (map[string]any, error) {
	keys := map[string]any{}
	dec := yaml.NewDecoder(bytes.NewReader(b))
	dec.KnownFields(true)
	if err := dec.Decode(v); err != nil && !errors.Is(err, io.EOF) {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if err := yaml.Unmarshal(b, &keys); err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return keys, nil
}

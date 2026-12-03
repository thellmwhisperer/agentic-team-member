package config

import (
	"fmt"
	"path/filepath"
	"strings"
	"time"

	installed "github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// Limits controls the lifetime of commands, scratch and history, and the plan's timing and vocabulary.
type Limits struct {
	Hang               time.Duration `yaml:"hang" json:"hang"`
	HelperTimeout      time.Duration `yaml:"helper_timeout" json:"helper_timeout"`
	ChecksTimeout      time.Duration `yaml:"checks_timeout" json:"checks_timeout"`
	DeliveryTimeout    time.Duration `yaml:"delivery_timeout" json:"delivery_timeout"`
	AgentTimeout       time.Duration `yaml:"agent_timeout" json:"agent_timeout"`
	ScratchRetention   time.Duration `yaml:"scratch_retention" json:"scratch_retention"`
	ScratchPerCall     bool          `yaml:"scratch_per_call" json:"scratch_per_call"`
	HistoryRuns        int           `yaml:"history_runs" json:"history_runs"`
	ServerIdle         time.Duration `yaml:"server_idle" json:"server_idle"`
	HelloLimit         time.Duration `yaml:"hello_limit" json:"hello_limit"`
	PlanPoll           time.Duration `yaml:"plan_poll" json:"plan_poll"`
	PlanRemind         time.Duration `yaml:"plan_remind" json:"plan_remind"`
	PlanDependsHeading string        `yaml:"plan_depends_heading" json:"plan_depends_heading"`
}

type installedPolicy struct {
	Policy `yaml:",inline"`
	Limits Limits `yaml:"limits"`
}

// defaults holds the value of each key the installed defaults.yaml lacks, or of every key when it is absent.
var defaults = installedPolicy{Policy: Policy{DeliveryRules: BuiltInDelivery(),
	PonytailRules: DefaultPonytailRules(), Decisions: DefaultDecisions()}, Limits: Limits{
	Hang: 10 * time.Minute, HelperTimeout: 10 * time.Minute, ScratchRetention: 7 * 24 * time.Hour,
	ScratchPerCall: true, HistoryRuns: 200, ServerIdle: 10 * time.Minute, HelloLimit: 2 * time.Minute,
	PlanPoll: time.Minute, PlanRemind: 30 * time.Minute, PlanDependsHeading: "Depends on",
}}

func readDefaults() (installedPolicy, error) {
	p, _, _, err := readDefaultsKeys()
	return p, err
}

// readDefaultsKeys is readDefaults with the installed file's path and top-level keys, nil when it is absent.
func readDefaultsKeys() (installedPolicy, map[string]any, string, error) {
	p := defaults
	dir, err := installed.Dir()
	if err != nil {
		return p, nil, "", err
	}
	path := filepath.Join(dir, "defaults.yaml")
	keys, err := decode(path, &p)
	p.Sandbox.From = writeSource(keys, path, "")
	return p, keys, path, err
}

// DefaultLimits is the limits without an installed defaults.yaml, also used before repository configuration
// can be read.
func DefaultLimits() Limits { return defaults.Limits }

// InstalledLimits reads defaults.yaml, with DefaultLimits for missing keys.
func InstalledLimits() (Limits, error) {
	p, err := readDefaults()
	return p.Limits, err
}

// ReadLimits reads the policy for commands that need limits without the run's required project keys.
func ReadLimits(root string) (Limits, error) {
	limits, err := InstalledLimits()
	if err != nil {
		return limits, err
	}
	path := filepath.Join(root, ".atm.yaml")
	project := struct {
		Limits Limits         `yaml:"limits"`
		Other  map[string]any `yaml:",inline"`
	}{Limits: limits}
	_, err = decode(path, &project)
	if err == nil {
		err = project.Limits.validate(path)
	}
	return project.Limits, err
}

func (l Limits) validate(path string) error {
	for _, d := range []struct {
		key   string
		value time.Duration
	}{
		{"hang", l.Hang}, {"helper_timeout", l.HelperTimeout}, {"checks_timeout", l.ChecksTimeout},
		{"delivery_timeout", l.DeliveryTimeout}, {"agent_timeout", l.AgentTimeout},
		{"scratch_retention", l.ScratchRetention}, {"server_idle", l.ServerIdle},
		{"hello_limit", l.HelloLimit}, {"plan_remind", l.PlanRemind},
	} {
		if d.value < 0 {
			return fmt.Errorf("%s: limits.%s must be nonnegative", path, d.key)
		}
	}
	switch {
	case l.HistoryRuns < 1:
		return fmt.Errorf("%s: limits.history_runs must be positive", path)
	case l.PlanPoll <= 0:
		return fmt.Errorf("%s: limits.plan_poll must be positive", path)
	case strings.TrimSpace(l.PlanDependsHeading) == "":
		return fmt.Errorf("%s: limits.plan_depends_heading must name a heading", path)
	}
	return nil
}

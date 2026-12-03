package config

import (
	"fmt"
	"slices"
	"time"
)

// Decisions controls retries, operator questions, and the steps a run can resume or skip.
type Decisions struct {
	ReportRetries  int           `yaml:"report_retries"`
	FlakyReruns    int           `yaml:"flaky_reruns"`
	AutoFixRows    []string      `yaml:"auto_fix_rows"`
	MaxFixRounds   int           `yaml:"max_fix_rounds"`
	AnswerTimeout  time.Duration `yaml:"answer_timeout"`
	Answers        []string      `yaml:"answers"`
	AskableSteps   []string      `yaml:"askable_steps"`
	ResumableSteps []string      `yaml:"resumable_steps"`
	ResumeAnyUnit  bool          `yaml:"resume_any_unit"`
	SkippableSteps []string      `yaml:"skippable_steps"`
}

// DefaultDecisions is the policy for installations whose defaults.yaml lacks these keys.
func DefaultDecisions() Decisions {
	return Decisions{
		ReportRetries: 1, FlakyReruns: 1, AutoFixRows: []string{"test", "lint"},
		Answers: []string{"approve", "fix", "stop"}, AskableSteps: []string{"checks", "ponytail", "delivery"},
		ResumableSteps: []string{"checks", "ponytail", "delivery"}, SkippableSteps: []string{"delivery", "ponytail"},
	}
}

func (d Decisions) validate(path string) error {
	for _, setting := range []struct {
		key      string
		negative bool
	}{
		{"report_retries", d.ReportRetries < 0}, {"flaky_reruns", d.FlakyReruns < 0},
		{"max_fix_rounds", d.MaxFixRounds < 0}, {"answer_timeout", d.AnswerTimeout < 0},
	} {
		if setting.negative {
			return fmt.Errorf("%s: decisions.%s must be nonnegative", path, setting.key)
		}
	}
	steps := []string{"agent", "checks", "ponytail", "delivery"}
	for _, setting := range []struct {
		key      string
		set, all []string
	}{
		{"auto_fix_rows", d.AutoFixRows, []string{"install", "test", "e2e", "typecheck", "lint"}},
		{"answers", d.Answers, []string{"approve", "fix", "stop"}},
		{"askable_steps", d.AskableSteps, steps}, {"resumable_steps", d.ResumableSteps, steps},
		{"skippable_steps", d.SkippableSteps, []string{"checks", "ponytail", "delivery"}},
	} {
		for _, value := range setting.set {
			if !slices.Contains(setting.all, value) {
				return fmt.Errorf("%s: decisions.%s: unknown value %q", path, setting.key, value)
			}
		}
	}
	return nil
}

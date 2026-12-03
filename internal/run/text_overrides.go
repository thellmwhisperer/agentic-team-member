package run

import (
	"crypto/sha256"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

var textNames = []string{"system-md", "brief-template", "fix-brief-template", "ponytail-brief-template",
	"ponytail-skill", "ponytail-review-skill", "rejection-message", "resume-prompt"}

// installedTexts are the defaults installed beside atm, by text name, as paths under share.Dir; acp-skill, the
// skill ending the brief of an agent briefOnly names, has no flag.
var installedTexts = map[string]string{"system-md": "SYSTEM.md", "brief-template": "brief.md.tmpl",
	"ponytail-brief-template": "brief-ponytail.md.tmpl", "ponytail-skill": "skills/ponytail/SKILL.md",
	"ponytail-review-skill": "skills/ponytail-review/SKILL.md", "acp-skill": "acp-skill.md.tmpl",
	"resume-prompt": "resume-prompt.md.tmpl"}

type textFile struct {
	File   string `json:"file"`
	SHA256 string `json:"sha256"`
}

func (a *agent) textFlags(fs *flag.FlagSet) {
	for _, name := range textNames {
		fs.Func(name, "a file replacing "+name+" for this run; an empty file turns the text off", func(path string) error {
			if a.textFiles == nil {
				a.textFiles = map[string]string{}
			}
			a.textFiles[name] = path
			return nil
		})
	}
}

// readTexts reads the files of the text flags, then the defaults installed beside atm.
func (a *agent) readTexts() error {
	for _, name := range textNames {
		file, ok := a.textFiles[name]
		if !ok {
			continue
		}
		path, err := filepath.Abs(file)
		var b []byte
		if err == nil {
			b, err = os.ReadFile(path)
		}
		if err != nil {
			return fmt.Errorf("--%s: %w", name, err)
		}
		if a.texts == nil {
			a.texts = map[string]*runSystemPrompt{}
		}
		a.texts[name] = &runSystemPrompt{File: path, SHA256: fmt.Sprintf("%x", sha256.Sum256(b)), Text: string(b)}
	}
	var errs []error
	a.installed = make(map[string]string, len(installedTexts))
	for name, file := range installedTexts {
		text, err := share.Read(file)
		a.installed[name], errs = text, append(errs, err)
	}
	return errors.Join(errs...)
}

func (a agent) text(name, fallback string) string {
	if replacement := a.texts[name]; replacement != nil {
		return replacement.Text
	}
	return fallback
}

// installedText is the run's text name: its replacement, else the default installed beside atm.
func (a agent) installedText(name string) string {
	return a.text(name, a.installed[name])
}

func (a agent) textMetadata() map[string]textFile {
	files := make(map[string]textFile, len(a.texts))
	for name, replacement := range a.texts {
		files[name] = textFile{File: replacement.File, SHA256: replacement.SHA256}
	}
	return files
}

func (a agent) skillName(skill string) string {
	if replacement := a.texts[skill+"-skill"]; replacement != nil && replacement.Text == "" {
		return ""
	}
	return skill
}

func (a agent) placeSkill(clone, skill string) (string, error) {
	skill = a.skillName(skill)
	return placeSkill(clone, a.Harness, skill, a.installedText(skill+"-skill"))
}

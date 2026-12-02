// Package share reads the texts ATM installs beside its binary: <prefix>/share/atm, when atm is <prefix>/bin/atm.
// The binary holds none of them.
package share

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
)

// Beside is the directory of the texts installed beside the atm at exe, a path with its symlinks resolved.
func Beside(exe string) string {
	return filepath.Join(filepath.Dir(filepath.Dir(exe)), "share", "atm")
}

// Dir is the directory of the installed texts. A test running ATM's code in its own process replaces it.
var Dir = func() (string, error) {
	exe, err := os.Executable()
	if err == nil {
		exe, err = filepath.EvalSymlinks(exe)
	}
	return Beside(exe), err
}

// Read is the installed text name, a slash-separated path under Dir; its error names the file it looked for and,
// when the file is missing, install.sh, which installs the texts of an atm that has none.
func Read(name string) (string, error) {
	dir, err := Dir()
	var b []byte
	if err == nil {
		b, err = os.ReadFile(filepath.Join(dir, filepath.FromSlash(name)))
	}
	if errors.Is(err, fs.ErrNotExist) {
		err = fmt.Errorf("%w: install atm with install.sh, which installs its texts beside it", err)
	}
	return string(b), err
}

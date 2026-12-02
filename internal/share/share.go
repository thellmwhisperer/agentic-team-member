// Package share reads the texts ATM installs beside its binary: <prefix>/share/atm, when atm is <prefix>/bin/atm.
// The binary holds none of them.
package share

import (
	"os"
	"path/filepath"
)

// Dir is the directory of the installed texts. A test running ATM's code in its own process replaces it.
var Dir = func() (string, error) {
	exe, err := os.Executable()
	if err == nil {
		exe, err = filepath.EvalSymlinks(exe)
	}
	return filepath.Join(filepath.Dir(filepath.Dir(exe)), "share", "atm"), err
}

// Read is the installed text name, a slash-separated path under Dir; its error names the file it looked for.
func Read(name string) (string, error) {
	dir, err := Dir()
	var b []byte
	if err == nil {
		b, err = os.ReadFile(filepath.Join(dir, filepath.FromSlash(name)))
	}
	return string(b), err
}

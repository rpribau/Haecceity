package wordfreq

import (
	"sort"
	"strings"
)

type WordCount struct {
	Word  string
	Count int
}

// TopWords returns the n most frequent words of text, case-insensitively,
// most frequent first; ties are broken alphabetically.
func TopWords(text string, n int) []WordCount {
	counts := map[string]int{}
	for _, w := range strings.Fields(text) {
		counts[strings.ToLower(w)]++
	}
	out := make([]WordCount, 0, len(counts))
	for w, c := range counts {
		out = append(out, WordCount{w, c})
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].Count != out[j].Count {
			return out[i].Count > out[j].Count
		}
		return out[i].Word < out[j].Word
	})
	if n > len(out) {
		n = len(out)
	}
	return out[:n]
}

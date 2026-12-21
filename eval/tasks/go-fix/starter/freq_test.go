package wordfreq

import (
	"reflect"
	"testing"
)

func TestTopWords(t *testing.T) {
	got := TopWords("the cat The dog the cat bird", 2)
	want := []WordCount{{"the", 3}, {"cat", 2}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestTies(t *testing.T) {
	got := TopWords("b a c", 3)
	want := []WordCount{{"a", 1}, {"b", 1}, {"c", 1}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestFewerThanN(t *testing.T) {
	got := TopWords("x", 5)
	want := []WordCount{{"x", 1}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

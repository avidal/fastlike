package fastlike

import (
	"testing"
	"time"
)

func TestPurgeOnlyReachesTaggedObjects(t *testing.T) {
	type object struct{ lang, tag, vary string }
	tests := []struct {
		name    string
		objects []object
		purged  string
		left    string
	}{
		{"replaced object", []object{{"en", "old", "accept-language"}, {"en", "new", "accept-language"}}, "old", "en"},
		{"object that replaced another", []object{{"en", "old", "Accept-Language"}, {"en", "new", "accept-language"}}, "new", ""},
		{"one variant of two", []object{{"en", "old", "accept-language"}, {"fr", "new", "accept-language"}}, "old", "fr"},
	}
	purges := map[string]func(*Cache, string) int{
		"hard": (*Cache).PurgeSurrogateKey,
		"soft": (*Cache).SoftPurgeSurrogateKey,
	}
	for _, tt := range tests {
		for kind, purge := range purges {
			t.Run(kind+" purge of "+tt.name, func(t *testing.T) {
				c := NewCache()
				key := []byte("key")
				headers := func(lang string) []byte { return []byte("Accept-Language: " + lang + "\r\n") }
				for _, o := range tt.objects {
					c.Insert(key, &CacheWriteOptions{
						MaxAgeNs:       uint64(time.Minute),
						VaryRule:       o.vary,
						RequestHeaders: headers(o.lang),
						SurrogateKeys:  []string{o.tag},
					}).FinishWrite()
				}

				if purged := purge(c, tt.purged); purged != 1 {
					t.Errorf("purged %d objects, want 1", purged)
				}
				left := ""
				for _, lang := range []string{"en", "fr"} {
					if c.Lookup(key, &CacheLookupOptions{RequestHeaders: headers(lang)}).State.Found {
						left += lang
					}
				}
				if left != tt.left {
					t.Errorf("objects left: %q, want %q", left, tt.left)
				}
			})
		}
	}
}

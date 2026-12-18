package main

// The manifest host set: the legacy hosts keep working, and the desktop-piece
// hosts are added beside them.
var pluginKnownHosts = map[string]bool{
	"framePopout":        true,
	"desktopWidget":      true,
	"topbarGlyph":        true,
	"slot:bar":           true,
	"slot:background":    true,
	"slot:lock":          true,
	"slot:launcher":      true,
	"slot:notifications": true,
	"slot:osd":           true,
	"slot:session":       true,
	"panel":              true,
	"overlay":            true,
}

// pluginSlotHosts are the hosts that hold exactly one plugin at a time.
var pluginSlotHosts = []string{
	"slot:bar",
	"slot:background",
	"slot:lock",
	"slot:launcher",
	"slot:notifications",
	"slot:osd",
	"slot:session",
}

// pluginInterfaceID returns the versioned PluginKit interface name for a host.
func pluginInterfaceID(host string) string {
	switch host {
	case "framePopout":
		return "framePopout@1"
	case "desktopWidget":
		return "desktopWidget@1"
	case "topbarGlyph":
		return "topbarGlyph@1"
	case "panel":
		return "panel@1"
	case "overlay":
		return "overlay@1"
	default:
		return host[5:] + "@1" // "slot:bar" -> "bar@1"
	}
}

// pluginHostKinds classifies a host: slot, panel, overlay or legacy.
func pluginHostKinds(host string) string {
	switch host {
	case "slot:bar", "slot:background", "slot:lock", "slot:launcher",
		"slot:notifications", "slot:osd", "slot:session":
		return "slot"
	default:
		if host == "panel" || host == "overlay" {
			return host
		}
		return "legacy"
	}
}

// pluginSlotName returns the slot name without the prefix.
func pluginSlotName(host string) string {
	return host[len("slot:"):]
}

// pluginSupportedInterfaceVersion is the PluginKit interface version this
// shell understands for the desktop-piece hosts.
const pluginSupportedInterfaceVersion = "1.0"

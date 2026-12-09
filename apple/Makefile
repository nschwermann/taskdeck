# Build, test and install the Taskdeck apps. Run from apple/ (or `make -C apple …`).
#
#   make test                 TaskdeckKit's tests
#   make install-mac          build Release and copy to /Applications
#   make install-ios DEVICE=<name or UDID>   build and install on a connected iPhone
#
# Personal signing settings live in Config/Local.xcconfig (see Local.example.xcconfig).

PROJECT := Taskdeck.xcodeproj
DERIVED := build/DerivedData
XCB     := xcodebuild -project $(PROJECT) -derivedDataPath $(DERIVED) -skipPackagePluginValidation -quiet

# With no team configured, sign the Mac app to run locally.
TEAM := $(shell sed -n 's/^DEVELOPMENT_TEAM *= *\([A-Z0-9]*\).*/\1/p' Config/Local.xcconfig 2>/dev/null)
ifeq ($(TEAM),)
MAC_SIGNING := CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual
else
MAC_SIGNING := -allowProvisioningUpdates
endif

.PHONY: project test mac install-mac ios install-ios clean

project:
	xcodegen -q

test:
	cd TaskdeckKit && swift test

mac: project
	$(XCB) -scheme Taskdeck-macOS -configuration Release $(MAC_SIGNING) build

install-mac: mac
	-pkill -x Taskdeck
	rm -rf /Applications/Taskdeck.app
	cp -R $(DERIVED)/Build/Products/Release/Taskdeck.app /Applications/
	open /Applications/Taskdeck.app

ios: project
	@test -n "$(TEAM)" || { echo "Set DEVELOPMENT_TEAM in Config/Local.xcconfig to install on a device."; exit 1; }
	$(XCB) -scheme Taskdeck-iOS -configuration Release -destination 'generic/platform=iOS' \
		-allowProvisioningUpdates -allowProvisioningDeviceRegistration build

install-ios: ios
	@test -n "$(DEVICE)" || { echo "Usage: make install-ios DEVICE=<name or UDID> (see: xcrun devicectl list devices)"; exit 1; }
	xcrun devicectl device install app --device "$(DEVICE)" $(DERIVED)/Build/Products/Release-iphoneos/Taskdeck.app

clean:
	rm -rf build $(PROJECT)

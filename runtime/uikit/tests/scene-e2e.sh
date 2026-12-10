#!/usr/bin/env bash
# scene-e2e.sh <shots-dir> - the iOS 13 scene lifecycle from an Xcode-template-shaped Info.plist,
# UITabBarController / UITabBarItem, and the default 393x852 device screen with its safe area
# (apps/uikit_scene.m, apps/uikit_scene-Info.plist, apps/uikit_scene-sb-Info.plist).
SHOTS=${1:-/tmp/uikit-shots}
export MACBOX_UIKIT_SCREEN=393x852   # the default device (safe area 54/34)
. "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitScene
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitScen[e]"
e2e_build "$APP" "$E2E_HERE/apps/uikit_scene.m" --plist "$E2E_HERE/apps/uikit_scene-Info.plist" || exit 1
MACBOX_UIKIT_TRACE=scene,tabbar e2e_launch "$APP.app" /tmp/uikit_scene.log || exit 1
line() { grep -n -m1 -- "$1" $LOG | cut -d: -f1; }
shot 140-scene-tabs-home
check "launch order: didFinishLaunching, configurationForConnecting, willConnect, willEnterForeground, didBecomeActive" \
	'a=$(line "^APP didFinishLaunching"); b=$(line "^APP configurationForConnecting"); c=$(line "^SCENE willConnect"); d=$(line "^SCENE willEnterForeground"); e=$(line "^SCENE didBecomeActive"); [ -n "$e" ] && [ $a -lt $b ] && [ $b -lt $c ] && [ $c -lt $d ] && [ $d -lt $e ]'
check "no scene before didFinishLaunching; one connected at willConnect" 'grep -q "^APP didFinishLaunching connected=0" $LOG && grep -q "^SCENE willConnect .* connected=1" $LOG'
check "manifest: UIWindowScene, role Application, delegate class SceneDelegate from the configuration named in code" \
	'grep -q "^SCENE willConnect class=UIWindowScene role=UIWindowSceneSessionRoleApplication config=\"Default Configuration\" delegateClass=SceneDelegate state=-1" $LOG'
check "activation states: ForegroundInactive (1) at willEnterForeground, ForegroundActive (0) at didBecomeActive" \
	'grep -q "^SCENE willEnterForeground state=1" $LOG && grep -q "^SCENE didBecomeActive state=0" $LOG'
check "initWithWindowScene: window = screen = 393x852, safe area 54,0,34,0, joined the scene" \
	'grep -q "^SCENE window frame=0,0,393,852 screen=0,0,393,852 safe=54,0,34,0 inScene=1 sceneWindows=1" $LOG'
check "systemImageNamed: house and gear give images" 'grep -q "^SCENE window .* symbols=1,1" $LOG'
check "nav bar below the status bar (y 54), tab bar 49+34 at the bottom, Home content between" \
	'grep -q "^GEOM navbar frame=0,54,393,44 tabbar frame=0,769,393,83 hidden=0 items=3 selected=Home" $LOG && grep -q "^GEOM Home view=0,98,393,671 safe=0,0,0,0" $LOG'
check "pixels: bar colour under the status bar, selected Home icon blue, Settings icon grey, red badge on Favorites" \
	'c=$(px 140-scene-tabs-home 200 20); (isgray "$c" || iswhite "$c") && anyof isblue 140-scene-tabs-home 50 774 30 26 && ! anyof isblue 140-scene-tabs-home 181 774 30 26 && anyof isgray 140-scene-tabs-home 181 774 30 26 && anyof isred 140-scene-tabs-home 330 772 25 20'

mark; tap 196 789
check "tab Settings: Home willDisappear, Settings willAppear, Home didDisappear, Settings didAppear" \
	'[ "$(since | grep ^LIFE | grep -v viewDidLoad | tr "\n" "|")" = "LIFE Home viewWillDisappear|LIFE Settings viewWillAppear|LIFE Home viewDidDisappear|LIFE Settings viewDidAppear|" ]'
check "tab Settings: shouldSelect then didSelect, selectedIndex 1" 'has "TAB shouldSelect 1 -> YES" && has "TAB didSelect 1 selectedIndex=1"'
shot 141-scene-tab-settings
check "pixels: Settings icon now blue, Home icon grey" 'anyof isblue 141-scene-tab-settings 181 774 30 26 && ! anyof isblue 141-scene-tab-settings 50 774 30 26'

mark; tap 327 789
check "delegate veto: first tap on Favorites refused, nothing changes" 'has "TAB shouldSelect 2 -> NO" && ! has "TAB didSelect 2" && ! has "LIFE Fav viewWillAppear"'
mark; tap 327 789
check "second tap on Favorites selects it (index 2)" 'has "TAB shouldSelect 2 -> YES" && has "TAB didSelect 2 selectedIndex=2" && has "LIFE Fav viewDidAppear"'
check "safe area: Fav view 0,0,393,769 has top inset 54; box pinned to the safe-area guide is 20,54,353,715" \
	'grep -q "^GEOM Fav view=0,0,393,769 safe=54,0,0,0" $LOG && grep -q "^GEOM Fav box=20,54,353,715" $LOG'
shot 142-scene-fav-safe-area
check "pixels: orange box inside the safe area, white above it (status bar area)" \
	'read -r r g b < <(rgb "$(px 142-scene-fav-safe-area 196 400)"); [ $r -gt 200 ] && [ $g -gt 100 ] && [ $g -lt 180 ] && [ $b -lt 60 ] && iswhite "$(px 142-scene-fav-safe-area 196 30)"'

tap 65 789
mark; tap 196 160
check "hidesBottomBarWhenPushed: bar hidden while Detail is on top; Detail fills to the bottom (safe bottom 34)" \
	'has "GEOM tabbar hidden=1 .* stack=2" && grep -q "^GEOM Detail view=0,98,393,754 safe=0,0,34,0" $LOG'
shot 143-scene-detail-no-tabbar
check "pixels: Detail green where the tab bar was" 'read -r r g b < <(rgb "$(px 143-scene-detail-no-tabbar 196 800)"); [ $g -gt 240 ] && [ $r -lt 240 ]'
mark; tap 30 76
check "back: Home appears again with the tab bar shown" 'has "LIFE Home viewDidAppear" && has "GEOM navbar frame=0,54,393,44 tabbar frame=0,769,393,83 hidden=0"'
mark; tap 196 240
check "push Plain keeps the tab bar" 'has "GEOM tabbar hidden=0 .* stack=2"'
mark; tap 65 789
check "tapping the selected tab pops its navigation stack to the root" 'has "TAB didSelect 0 selectedIndex=0" && has "STACK depth 1" && has "LIFE Home viewDidAppear"'
echo "-- app log (last 20 lines):"; tail -20 $LOG
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitScen[e]"

# Xcode's default template: the scene's window comes from UISceneStoryboardFile (Main.storyboardc).
SB=$OUT/apps/UIKitSceneSB
e2e_kill "/Volumes/SystemRoot$SB.app/UIKitSceneS[B]"
e2e_build "$SB" "$E2E_HERE/apps/uikit_scene.m" --plist "$E2E_HERE/apps/uikit_scene-sb-Info.plist" || exit 1
python3 "$E2E_HERE/tests/make-test-nibs.py" "$SB.app" >/dev/null
MACBOX_UIKIT_TRACE=scene e2e_launch "$SB.app" /tmp/uikit_scene_sb.log || exit 1
shot 144-scene-storyboard
check "UISceneStoryboardFile: window and root NibStoryVC exist before willConnect, view nib outlet connected" \
	'grep -q "storyboard Main: root NibStoryVC" $LOG && grep -q "^SCENE storyboard window root=NibStoryVC" $LOG && grep -q "^SB NibStoryVC viewDidLoad label=Hello from Main.storyboard" $LOG'
check "storyboard scene becomes active" 'grep -q "^SCENE didBecomeActive state=0" $LOG'
e2e_kill "/Volumes/SystemRoot$SB.app/UIKitSceneS[B]"
echo "scene e2e: $ok passed, $bad failed"
[ $bad = 0 ]

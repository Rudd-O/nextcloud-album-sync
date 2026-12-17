// https://github.com/Rudd-O/shared-jenkins-libraries
@Library('shared-jenkins-libraries@master') _

// Build and test every push on the 'rust && android' agent; on a version tag
// (v<major>.<minor>.<micro>) additionally cut the GitHub release: the agent
// builds the three editions (Android aligned-but-unsigned, via
// ANDROID_UNSIGNED=1), then master creates the draft release with the
// CHANGES.md notes, signs the APK and publishes — the draft only ever exists
// between a successful build and the publish flip, so a failed build leaves
// nothing behind.  The keystore secrets are materialized only inside
// master's withCredentials step, so the build agent never sees them.  See
// AGENTS.md -> Releasing.
//
// Jenkins-side prerequisites: credentials 'github-release-token' (string;
// repo token with contents:write), 'android-release-keystore' (secret file)
// and 'android-release-keystore-pass' (secret text); the master node needs
// gh, git and Android build-tools for apksigner (RPM-provisioned — the
// pipeline installs no software anywhere); the agent node needs rust, a JDK,
// an Android SDK with build-tools (same rule) and dnf for the rest.
pipeline {
	agent { label 'master' }
	options {
		skipDefaultCheckout()
		buildDiscarder(logRotator(numToKeepStr: '50', artifactNumToKeepStr: '1'))
	}
	stages {
		stage('Begin') {
			steps {
				announceBeginning()
				script {
					funcs.durable()
				}
			}
		}
		stage('Checkout') {
			steps {
				dir('src') {
					checkout([
						$class: 'GitSCM',
						branches: scm.branches,
						extensions: [
							[$class: 'CleanBeforeCheckout'],
							[
								$class: 'SubmoduleOption',
								disableSubmodules: false,
								parentCredentials: false,
								recursiveSubmodules: true,
								trackingSubmodules: false
							],
						],
						userRemoteConfigs: scm.userRemoteConfigs,
					])
					script {
						env.RELEASE_TAG = sh(
							returnStdout: true,
							script: 'git tag --points-at HEAD 2>/dev/null | head -1'
						).trim()
						env.CRATE_VERSION = sh(
							returnStdout: true,
							script: '''sed -n 's/^version[[:space:]]*=[[:space:]]*"\\([^"]*\\)"/\\1/p' Cargo.toml | head -1'''
						).trim()
					}
					stash name: 'source'
				}
			}
		}
		stage('Resolve the tag') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				dir('src') {
					script {
						if (env.RELEASE_TAG !=~ /^v[0-9]+\.[0-9]+\.[0-9]+$/) {
							error "'${env.RELEASE_TAG}' is not a version tag (v<major>.<minor>.<micro> expected)"
						}
						if (env.RELEASE_TAG.minus('v') != env.CRATE_VERSION) {
							error "tag ${env.RELEASE_TAG} does not match the crate version (${env.CRATE_VERSION})"
						}
					}
				}
			}
		}
		stage('Build and test') {
			agent { label 'rust && android' }
			steps {
				dir('src') {
					unstash 'source'
					script {
						funcs.dnfInstall(['gtk4-devel', 'mingw64-gcc'])
					}
					sh '''
						set -eu
						# The pipeline never installs the Android SDK: nothing may
						# be installed on the master, and the agent must use the
						# preinstalled (RPM-provisioned, outside $HOME) SDK.  Fail
						# loudly when it is missing instead of installing anything.
						BT=""
						for d in "${ANDROID_HOME:-}" "$PWD/.android-sdk" "$HOME/Android/Sdk" /usr/local/lib/android/sdk; do
							[ -n "$d" ] && [ -d "$d/build-tools" ] && { BT="$d"; break; }
						done
						[ -n "$BT" ] || { echo "no Android SDK build-tools on this agent (set ANDROID_HOME or install the SDK)" >&2; exit 1; }
						echo "android sdk: $BT"
						rustup target add x86_64-pc-windows-gnu 2>/dev/null \
							|| echo "no rustup here; the windows target must be preinstalled"
						cargo test
						cargo clippy --all-targets
						cargo clippy --target x86_64-pc-windows-gnu --all-targets
					'''
					sh '''
						set -eu
						rm -rf dist
						export JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v java)")")")"
						(cd android && ./gradlew testDebugUnitTest --console=plain)
						ANDROID_UNSIGNED=1 ./scripts/build-android.sh
						cargo build --release
						cargo build --release --target x86_64-pc-windows-gnu
						mkdir -p dist
						cp target/release/nextcloud-album-sync \
							"dist/nextcloud-album-sync-${CRATE_VERSION}-linux-x86_64"
						cp target/x86_64-pc-windows-gnu/release/nextcloud-album-sync.exe \
							"dist/nextcloud-album-sync-${CRATE_VERSION}-windows-x86_64.exe"
						file dist/*
					'''
					stash includes: 'dist/*', name: 'dist'
				}
			}
		}
		// The draft exists only from here on: a build that fails must not
		// leave an empty draft behind, and the draft is only ever a holding
		// place between the first asset upload and the publish flip.
		stage('Release draft') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				dir('src') {
					withCredentials([string(credentialsId: 'github-release-token', variable: 'GH_TOKEN')]) {
						sh '''
							set -eu
							TAG="$RELEASE_TAG"
							awk -v v="${TAG#v}" '/^## / { inside = ($2 == v); next } inside' \
								CHANGES.md > notes.md || true
							[ -s notes.md ] || echo "Release ${TAG}." > notes.md
							gh release view "$TAG" > /dev/null 2>&1 \
								|| gh release create "$TAG" --draft \
									--title "$TAG" --notes-file notes.md
						'''
					}
				}
			}
		}
		stage('Sign and publish') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				dir('src') {
					unstash 'dist'
					withCredentials([
						string(credentialsId: 'github-release-token', variable: 'GH_TOKEN'),
						file(credentialsId: 'android-release-keystore', variable: 'KS_FILE'),
						string(credentialsId: 'android-release-keystore-pass', variable: 'KS_PASS'),
					]) {
						sh '''
							set -eu
							TAG="$RELEASE_TAG"
							APK="dist/nextcloud-album-sync-${CRATE_VERSION}-android.apk"
							UNSIGNED="dist/nextcloud-album-sync-${CRATE_VERSION}-android-unsigned.apk"
							[ -f "$UNSIGNED" ] || { echo "unsigned APK missing from the stash" >&2; exit 1; }
							# apksigner from the node's Android build-tools.
							BT="${ANDROID_HOME:-}"
							[ -d "$BT/build-tools" ] || BT="$PWD/.android-sdk"
							[ -d "$BT/build-tools" ] || BT="$HOME/Android/Sdk"
							[ -d "$BT/build-tools" ] || BT=/usr/local/lib/android/sdk
							[ -d "$BT/build-tools" ] || { echo "no Android build-tools on this node (set ANDROID_HOME)" >&2; exit 1; }
							BT="$(ls -1d "$BT"/build-tools/* | sort -V | tail -1)"
							"$BT/apksigner" sign --ks "$KS_FILE" --ks-pass "pass:$KS_PASS" \
								--key-pass "pass:$KS_PASS" --out "$APK" "$UNSIGNED"
							"$BT/apksigner" verify "$APK"
							rm -f "$UNSIGNED"
							gh release upload "$TAG" dist/* --clobber
							gh release edit "$TAG" --draft=false
							gh release view "$TAG" --json assets --jq '.assets[].name'
						'''
					}
				}
			}
		}
	}
	post {
		always {
			announceEnd(currentBuild.currentResult)
		}
	}
}

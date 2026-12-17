// https://github.com/Rudd-O/shared-jenkins-libraries
@Library('shared-jenkins-libraries@master') _

// Build, test and sign every push on the 'rust && android' agent; on a
// version tag (v<major>.<minor>.<micro>) additionally cut the GitHub
// release: the agent builds the three editions (Android aligned-but-
// unsigned, via ANDROID_UNSIGNED=1), then signs the APK with the keystore
// from the Jenkins secret store — build+test and sign are separate stages
// (the dist travels by stash between them), and the signing step is the
// only one that ever sees the key, on the node that has the Android SDK,
// so no node installs anything extra.  Master then lands the tag on GitHub
// (the tag carries its commit; the tag push only happens after a successful
// build), creates the draft release with the CHANGES.md notes anchored to
// it, and publishes once all assets are uploaded — a failed build leaves
// GitHub untouched.  See AGENTS.md -> Releasing.
//
// Jenkins-side prerequisites: credentials 'github-release-token' (string;
// repo token with contents:write), 'android-release-keystore' (secret file)
// and 'android-release-keystore-pass' (secret text); the master node needs
// gh and git; the agent node needs rust and an Android SDK with build-tools
// (preinstalled, RPM-provisioned — nothing is installed on the master);
// dnf covers the rest there: gtk4-devel, mingw64-gcc and the JDK
// (java-25-openjdk-headless — Gradle compiles through the in-process
// compiler API, so the javac binary from -devel is not needed).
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
						funcs.dnfInstall(['gtk4-devel', 'mingw64-gcc', 'java-25-openjdk-headless'])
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
		// Signing as its own stage: the keystore secrets exist only here,
		// and the signed dist travels by stash in case this stage lands on
		// a different executor of the same label.
		stage('Sign the APK') {
			agent { label 'rust && android' }
			steps {
				dir('src') {
					unstash 'dist'
					withCredentials([
						file(credentialsId: 'android-release-keystore', variable: 'KS_FILE'),
						string(credentialsId: 'android-release-keystore-pass', variable: 'KS_PASS'),
					]) {
						sh '''
							set -eu
							BT=""
							for d in "${ANDROID_HOME:-}" "$PWD/.android-sdk" "$HOME/Android/Sdk" /usr/local/lib/android/sdk; do
								[ -n "$d" ] && [ -d "$d/build-tools" ] && { BT="$d"; break; }
							done
							[ -n "$BT" ] || { echo "no Android SDK build-tools on this agent (set ANDROID_HOME or install the SDK)" >&2; exit 1; }
							APK="dist/nextcloud-album-sync-${CRATE_VERSION}-android.apk"
							UNSIGNED="dist/nextcloud-album-sync-${CRATE_VERSION}-android-unsigned.apk"
							"$BT/apksigner" sign --ks "$KS_FILE" --ks-pass "pass:$KS_PASS" \
								--key-pass "pass:$KS_PASS" --out "$APK" "$UNSIGNED"
							"$BT/apksigner" verify "$APK"
							rm -f "$UNSIGNED"
						'''
					}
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
							# Land the tag on GitHub before drafting: the release
							# anchors to the tag, and the tag needs its commit on
							# GitHub — pushing the tag carries the commit along.
							# (origin/master catches up on the next normal push;
							# the release commit is reachable via the tag
							# meanwhile.)  Re-runs are up-to-date-safe.
							git push "https://x-access-token:${GH_TOKEN}@github.com/Rudd-O/nextcloud-album-sync.git" \
								"refs/tags/$TAG:refs/tags/$TAG"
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
		stage('Publish the release') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				dir('src') {
					unstash 'dist'
					withCredentials([string(credentialsId: 'github-release-token', variable: 'GH_TOKEN')]) {
						sh '''
							set -eu
							TAG="$RELEASE_TAG"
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

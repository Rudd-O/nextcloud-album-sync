// https://github.com/Rudd-O/shared-jenkins-libraries
@Library('shared-jenkins-libraries@master') _

// Build, test and sign every push on the 'rust && android' agent; on a
// version tag (v<major>.<minor>.<micro>) additionally cut the GitHub
// release.  Release-ness comes from the job's BRANCH_NAME — the
// multibranch job for a discovered tag is named <job>/<tag> and its
// BRANCH_NAME is the tag — never from repo state (a master build sees
// the very same tag on its HEAD).  Only the toolchain provisioning
// serializes on the build-${NODE_NAME} lock — dnf and the SDK install
// touch shared state nothing else arbitrates; the cargo steps are
// concurrent-safe by construction (one CARGO_TARGET_DIR lane each,
// sccache between them, cargo's own target locks) and Gradle manages
// its own daemons, so the master and tag jobs of one push may overlap
// on the agent, and the four build lanes within one job run
// concurrently.  The agent builds the three
// editions (Android aligned-but-
// unsigned, via ANDROID_UNSIGNED=1), then signs the APK with the keystore
// from the Jenkins secret store — build+test and sign are separate stages
// (the dist travels by stash between them), and the signing step is the
// only one that ever sees the key, on the node that has the Android SDK
// (the agent provisions it into ~/.local/android-sdk; the master installs
// nothing).  Master then syncs origin — pushing
// the branch after a successful build and test, and the tag on a release
// build (only then; a failed build leaves GitHub untouched) — creates the
// draft release with the CHANGES.md notes anchored to the tag, and
// publishes once all assets are uploaded.  See AGENTS.md -> Releasing.
//
// Jenkins-side prerequisites: credentials 'github-release-token' (string;
// repo token with contents:write), 'android-release-keystore' (secret file)
// and 'android-release-keystore-pass' (secret text); the master node needs
// gh and git, and nothing is installed on it; the agent node needs rust,
// and dnf covers the rest there: gtk4-devel, mingw64-gcc, the JDK
// (java-25-openjdk-devel — Gradle's toolchain resolution probes for the
// JAVA_COMPILER capability, which the headless JRE does not provide;
// -devel owns bin/javac in the same /usr/lib/jvm tree), clippy
// (the Fedora RPM behind the `cargo clippy` subcommand), sccache
// (the content-keyed compile cache behind RUSTC_WRAPPER), xdotool,
// ImageMagick and xorg-x11-server-Xvfb (the headless GTK end-to-end run
// in the linux lane) and
// rust-std-static-x86_64-pc-windows-gnu (the windows cross std — Fedora
// ships no rustup-managed toolchain on the agent).  The agent
// provisions the Android SDK into ~/.local/android-sdk via
// scripts/setup-android.sh (idempotent, outside the workspace); the master
// installs nothing.
pipeline {
	agent { label 'master' }
	environment {
		// The GitHub repo (owner/name): gh reads GH_REPO natively, so every
		// gh release command targets it without needing a github remote in
		// the clone, and the origin push URL is built from it — one source
		// of truth for the upstream.
		GH_REPO = "Rudd-O/nextcloud-album-sync"
	}
	options {
		skipDefaultCheckout()
		// Builds of one job queue instead of running at once: two pushes to
		// the same branch must not build concurrently (the second origin
		// push would be rejected non-fast-forward).  Builds of different
		// jobs (branch vs tag) may overlap on the agent — provisioning
		// serializes on the node lock, the rest self-arbitrates.
		disableConcurrentBuilds()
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
					// Release-ness is Jenkins metadata, not repo state: the
					// multibranch job for a discovered tag is named
					// <job>/<tag> and BRANCH_NAME is the tag name; the master
					// job's BRANCH_NAME is "master", so the release-only
					// stages are unreachable there.  (Verified on the
					// pipeline-test harness: a tag push gives
					// BRANCH_NAME=vX.Y.Z, a branch push the branch name.)
					def ref = env.BRANCH_NAME ?: ''
					env.RELEASE_TAG = (ref ==~ /^v[0-9]+\.[0-9]+\.[0-9]+$/) ? ref : ''
					env.CRATE_VERSION = sh(
						returnStdout: true,
						script: '''sed -n 's/^version[[:space:]]*=[[:space:]]*"\\([^"]*\\)"/\\1/p' Cargo.toml | head -1'''
					).trim()
					// The compile-cache path component: JOB_NAME carries the
					// multibranch job's branch part ("nextcloud-album-sync"
					// on the branch job, "nextcloud-album-sync/v0.3.0" on a
					// tag job); the first segment is the project name, the
					// same for both, so branch and tag jobs share one cache
					// root.
					env.PROJECT_NAME_NO_SLASHES = env.JOB_NAME.tokenize('/')[0]
				}
				// The root workspace holds Jenkins's own @script/@tmp
				// machinery, which the Ant default excludes do not cover;
				// keep it out of the stash.
				stash name: 'source', excludes: '@script/**,@tmp/**'
			}
		}
		stage('Resolve the tag') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				script {
					// The version-pattern gate lives in the Checkout stage's
					// assignment (RELEASE_TAG is only ever a vX.Y.Z
					// BRANCH_NAME); what remains is the match against the
					// crate version.
					if (env.RELEASE_TAG.minus('v') != env.CRATE_VERSION) {
						error "tag ${env.RELEASE_TAG} does not match the crate version (${env.CRATE_VERSION})"
					}
				}
			}
		}
		stage('Build and test') {
			agent { label 'rust && android' }
			// The agent-side SDK location, set once for the whole stage
			// (setup-android.sh installs there; AGP and build-android.sh
			// resolve it from here).  Plus the compile cache: sccache keys
			// rustc outputs by content, so one cache serves every lane,
			// workspace and job.  Each cargo branch points
			// CARGO_TARGET_DIR at its own lane directory under
			// ~/.cache/rust/<project>/ — separate target dirs, separate
			// cargo locks, so concurrent cargo sessions (the parallel
			// branches below, or two jobs sharing the agent) never block
			// or corrupt each other.
			environment {
				ANDROID_HOME = "${HOME}/.local/android-sdk"
				RUSTC_WRAPPER = "sccache"
				SCCACHE_DIR = "${HOME}/.cache/sccache"
			}
			// Provision first (the one locked step), then the four lanes
			// concurrently, then Collect.  Each cargo branch owns its
			// target-dir lane and the android branch owns the Gradle
			// project, so the lanes share no lock-worthy resource; a
			// failing branch names itself in the log.
			stages {
				stage('Provision toolchain') {
					steps {
						// The one step that must not run concurrently: dnf
						// and the SDK install touch shared state (the package
						// DB, ~/.local/android-sdk) that no tool arbitrates.
						// Every other agent-side step self-arbitrates and runs
						// unlocked.
						lock(resource: "toolchain-${env.NODE_NAME}") {
							unstash 'source'
							script {
								funcs.dnfInstall(['gtk4-devel', 'mingw64-gcc',
								                  'java-25-openjdk-devel', 'clippy',
								                  'sccache',
								                  'at-spi2-core', 'python3-gobject',
								                  'xdotool', 'ImageMagick',
								                  'xorg-x11-server-Xvfb',
								                  'rust-std-static-x86_64-pc-windows-gnu'])
							}
							sh '''
								# The agent provisions the SDK into ~/.local/android-sdk
								# (idempotent, and outside the workspace so the clean
								# checkout between builds does not wipe it); the master
								# installs nothing at all.
								./scripts/setup-android.sh
								BT=""
								for d in "${ANDROID_HOME:-}" "$PWD/.android-sdk" "$HOME/Android/Sdk" /usr/local/lib/android/sdk; do
									[ -n "$d" ] && [ -d "$d/build-tools" ] && { BT="$d"; break; }
								done
								[ -n "$BT" ] || { echo "no Android SDK build-tools on this agent (set ANDROID_HOME or install the SDK)" >&2; exit 1; }
								rm -rf dist dist-staging qa
								# The windows target's std comes from the
								# rust-std-static-x86_64-pc-windows-gnu RPM (same
								# version line as the rust/cargo/clippy RPMs).
							'''
						}
					}
				}
				stage('Build and test (parallel)') {
					// Each cargo lane locks on node + CARGO_TARGET_DIR, spanning
					// build AND cp: cargo's target lock drops before the cp, so
					// this closes the window where a second job's build could
					// overwrite the binary mid-copy.  Same lane serializes across
					// jobs; lanes stay parallel to each other.  Android (Gradle,
					// per-workspace dir) needs no lock.
					//
					// A failing branch aborts its siblings: the build fails
					// either way, so letting them finish would only burn
					// the agent.
					failFast true
					parallel {
						stage('test') {
							environment {
								CARGO_TARGET_DIR = "${HOME}/.cache/rust/${PROJECT_NAME_NO_SLASHES}/test"
							}
							steps {
								lock(resource: "cargo-${env.NODE_NAME}-${env.CARGO_TARGET_DIR}") {
									sh '''
										# cargo clippy routes workspace crates
										# through clippy-driver and everything
										# else through RUSTC_WRAPPER, so the
										# dependency checks land in the sccache
										# cache like any other compilation.
										#
										# The lane's output is archived with
										# the build (qa/test/): tee streams
										# it to the console and captures it,
										# and the command's exit status rides
										# in a side file — a pipeline's status
										# is tee's, not the command's.
										mkdir -p qa/test
										rm -f /tmp/ncas-cargo-test-rc.$$
										( cargo test; echo $? > /tmp/ncas-cargo-test-rc.$$ ) 2>&1 | tee qa/test/cargo-test.log
										[ "$(cat /tmp/ncas-cargo-test-rc.$$)" -eq 0 ]
										rm -f /tmp/ncas-cargo-test-rc.$$
										rm -f /tmp/ncas-clippy-rc.$$
										( cargo clippy --all-targets; echo $? > /tmp/ncas-clippy-rc.$$ ) 2>&1 | tee qa/test/clippy.log
										[ "$(cat /tmp/ncas-clippy-rc.$$)" -eq 0 ]
										rm -f /tmp/ncas-clippy-rc.$$
									'''
								}
							}
						}
						stage('windows') {
							environment {
								CARGO_TARGET_DIR = "${HOME}/.cache/rust/${PROJECT_NAME_NO_SLASHES}/windows"
							}
							steps {
								lock(resource: "cargo-${env.NODE_NAME}-${env.CARGO_TARGET_DIR}") {
									sh '''
										cargo clippy --target x86_64-pc-windows-gnu --all-targets
										cargo build --release --target x86_64-pc-windows-gnu
										mkdir -p dist
										cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/nextcloud-album-sync.exe" \
											"dist/nextcloud-album-sync-${CRATE_VERSION}-windows-x86_64.exe"
									'''
								}
							}
						}
						stage('linux') {
							environment {
								CARGO_TARGET_DIR = "${HOME}/.cache/rust/${PROJECT_NAME_NO_SLASHES}/linux"
							}
							steps {
								lock(resource: "cargo-${env.NODE_NAME}-${env.CARGO_TARGET_DIR}") {
									sh '''
										cargo build --release
										mkdir -p dist
										cp "$CARGO_TARGET_DIR/release/nextcloud-album-sync" \
											"dist/nextcloud-album-sync-${CRATE_VERSION}-linux-x86_64"
									'''
									sh '''
										# The headless end-to-end run of the edition just
										# built, as its own step.  Still inside the lane
										# lock: two jobs on one node must not fight over
										# the Xvfb display or the artifacts dir.  The
										# binary comes from the lane's target dir, not
										# the repo's.  DISPLAY is cleared so the suite
										# always takes its Xvfb path, headless, even on
										# an agent that exports one.
										env -u DISPLAY \
										NCAS_GTK_E2E_BIN="$CARGO_TARGET_DIR/release/nextcloud-album-sync" \
										E2E_DISPLAY=":$((BUILD_NUMBER % 90 + 10))" \
										NCAS_E2E_EXFIL="jenkins.castle:/home/user/ncas-e2e-failures" \
										scripts/gtk-e2e.sh "$WORKSPACE/qa/linux"
									'''
								}
							}
						}
						stage('android') {
							steps {
								sh '''
									# AGP finds the SDK through the stage-level
									# ANDROID_HOME (or local.properties).
									export JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v java)")")")"
									(cd android && ./gradlew testDebugUnitTest --console=plain)
									# The lane's test output, archived with the
									# build: the JUnit XML and the HTML report.
									mkdir -p qa/android/junit qa/android/html
									cp -a android/app/build/test-results/testDebugUnitTest/. qa/android/junit/
									cp -a android/app/build/reports/tests/testDebugUnitTest/. qa/android/html/
									# The unsigned APK is the signing stage's
									# input, not a publishable binary: OUT_DIR
									# keeps it out of dist/, which holds only
									# the binaries that get published.
									OUT_DIR=dist-staging ANDROID_UNSIGNED=1 ./scripts/build-android.sh
								'''
							}
						}
					}
				}
				stage('Collect artifacts') {
					steps {
						sh 'file dist/*'
						// dist-staging (the unsigned APK) travels to the Sign
						// stage, which may land on a different executor.
						stash includes: 'dist/*,dist-staging/*', name: 'dist'
					}
				}
			}
			post {
				always {
					// What a run leaves behind, whatever the lanes' verdict:
					// dist/ holds the binaries that get published (the
					// unsigned APK intermediate lives in dist-staging/ and
					// is never archived — a master build has no signed APK
					// to archive; signing is release-only); qa/ holds each
					// lane's test output — the cargo lane's logs (qa/test/),
					// the GTK e2e's captures and logs (qa/linux/), the
					// Android unit tests' JUnit XML and HTML report
					// (qa/android/); the windows lane builds and lints, it
					// tests nothing.  Archived even when a lane failed — a
					// failed run's output is the evidence — and empty where
					// a lane produced nothing.
					archiveArtifacts artifacts: 'dist/*,qa/**',
						allowEmptyArchive: true,
						onlyIfSuccessful: false
				}
			}
		}
		// Origin sync: the buildserver trigger means GitHub knows nothing
		// until this point.  Push the branch after a successful build and
		// test; on a release build also push the tag (the tag carries its
		// commit, and only a successful build ever gets this far).  A
		// maintainer may still push to origin by hand; the pipeline makes
		// that unnecessary.
		stage('Push origin') {
			steps {
				withCredentials([string(credentialsId: 'github-release-token', variable: 'GH_TOKEN')]) {
					sh '''
						URL="https://x-access-token:${GH_TOKEN}@github.com/${GH_REPO}.git"
						if [ "${BRANCH_NAME:-}" = "master" ]; then
							git push "$URL" "$(git rev-parse HEAD):refs/heads/master"
						fi
						if [ -n "${RELEASE_TAG:-}" ]; then
							# SHA form: the tag job's checkout need not carry
							# a local refs/tags ref.  --force: a previous
							# attempt may have pushed the tag before failing
							# (this stage runs before Sign); the retry's
							# commit descends from it, so moving the tag
							# forward is the re-run-safe repair.
							git push --force "$URL" "$(git rev-parse HEAD):refs/tags/${RELEASE_TAG}"
						fi
					'''
				}
			}
		}
		// Signing as its own stage: the keystore secrets exist only here,
		// and the signed dist travels by stash in case this stage lands on
		// a different executor of the same label.  Only release builds sign
		// — a plain branch build has no release to feed.
		stage('Sign the APK') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			agent { label 'rust && android' }
			environment {
				ANDROID_HOME = "${HOME}/.local/android-sdk"
			}
			steps {
				// The sign stage may land on a different executor than the
				// build one; bring the source along too, so the provisioning
				// script and the dist layout exist wherever this runs.
				unstash 'source'
				unstash 'dist'
				withCredentials([
					file(credentialsId: 'android-release-keystore', variable: 'KS_FILE'),
					string(credentialsId: 'android-release-keystore-pass', variable: 'KS_PASS'),
				]) {
					sh '''
						# Same agent-side provisioning as the build stage (the
						# sign stage may land on a different executor).
						./scripts/setup-android.sh
						SDK=""
						for d in "${ANDROID_HOME:-}" "$PWD/.android-sdk" "$HOME/Android/Sdk" /usr/local/lib/android/sdk; do
							[ -n "$d" ] && [ -d "$d/build-tools" ] && { SDK="$d"; break; }
						done
						[ -n "$SDK" ] || { echo "no Android SDK build-tools on this agent (set ANDROID_HOME or install the SDK)" >&2; exit 1; }
						# apksigner lives under build-tools/<version>/, not at
						# the SDK root — highest version wins, the same
						# resolution scripts/build-android.sh uses.
						BT="$(ls -1d "$SDK"/build-tools/* 2>/dev/null | sort -V | tail -1)"
						[ -n "$BT" ] || { echo "no build-tools under $SDK" >&2; exit 1; }
						APK="dist/nextcloud-album-sync-${CRATE_VERSION}-android.apk"
						UNSIGNED="dist-staging/nextcloud-album-sync-${CRATE_VERSION}-android-unsigned.apk"
						"$BT/apksigner" sign --ks "$KS_FILE" --ks-pass "pass:$KS_PASS" \
							--key-pass "pass:$KS_PASS" --out "$APK" "$UNSIGNED"
						"$BT/apksigner" verify "$APK"
						rm -f "$UNSIGNED"
					'''
				}
				stash includes: 'dist/*', name: 'dist'
				// The archived binaries are the published ones: dist/ now
				// carries the signed APK; the unsigned intermediate stayed
				// in dist-staging/ and was never archived.
				archiveArtifacts artifacts: 'dist/*',
					allowEmptyArchive: true,
					onlyIfSuccessful: false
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
				withCredentials([string(credentialsId: 'github-release-token', variable: 'GH_TOKEN')]) {
					sh '''
						TAG="$RELEASE_TAG"
						# The tag landed on GitHub in the Push origin stage;
						# drafting just anchors the release to it.  Re-runs
						# are create-if-missing safe.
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
		stage('Publish the release') {
			when {
				expression { return env.RELEASE_TAG != '' }
			}
			steps {
				unstash 'dist'
				withCredentials([string(credentialsId: 'github-release-token', variable: 'GH_TOKEN')]) {
					sh '''
						TAG="$RELEASE_TAG"
						gh release upload "$TAG" dist/* --clobber
						gh release edit "$TAG" --draft=false
						gh release view "$TAG" --json assets --jq '.assets[].name'
					'''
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

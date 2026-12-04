#!/usr/bin/env bash

set -e -o pipefail


test_checkout () {
    if [[ ! -d ".git" ]]; then
        echo "fail:Repository not checked out (.git directory missing)" >> "$TEST_OUTPUT"
        return
    fi
    echo "success:Repository checked out successfully" >> "$TEST_OUTPUT"
}

# How deep the checkout goes: the most commits there are from HEAD to any commit it has,
# going the shortest way to each.
#
# This is what `fetch-depth` limits, and not how many commits there are on any one line of
# them. On the merge commit of a PR which is behind its base, commits of the base come by
# way of the PR as well, and so carry its first-parent line on past the depth.
checkout_depth () {
    git rev-list --parents HEAD | awk -v head="$(git rev-parse HEAD)" '
        {
            have[$1] = 1
            for (i = 2; i <= NF; i++) {
                parents[$1] = parents[$1] " " $i
            }
        }
        END {
            depth[head] = deepest = last = 1
            queue[1] = head
            for (next_ = 1; next_ <= last; next_++) {
                commit = queue[next_]
                count = split(parents[commit], parent, " ")
                for (i = 1; i <= count; i++) {
                    if ((parent[i] in have) && !(parent[i] in depth)) {
                        depth[parent[i]] = deepest = depth[commit] + 1
                        queue[++last] = parent[i]
                    }
                }
            }
            print deepest
        }'
}

test_depth () {
    local depth="${1}"
    local found
    found=$(checkout_depth)
    echo "Checkout depth: $found"
    if [[ "$found" -ne "${depth}" ]]; then
        echo "fail:Expected fetch-depth ${depth}, but got $found" >> "$TEST_OUTPUT"
    else
        echo "success:fetch-depth ${depth} applied correctly" >> "$TEST_OUTPUT"
        git log --oneline --first-parent
    fi
}

test_git_config () {
    # Verify git user.name is set
    expected_name="${1}"
    expected_email="${2}"
    GIT_NAME="$(git config --global user.name)"
    if [[ "$GIT_NAME" != "${expected_name}" ]]; then
        echo "fail:Expected git user.name '${expected_name}', got '$GIT_NAME'" >> "$TEST_OUTPUT"
    else
        echo "success:Git user.name correctly set: $GIT_NAME" >> "$TEST_OUTPUT"
    fi
    GIT_EMAIL=$(git config --global user.email)
    if [[ "$GIT_EMAIL" != "${expected_email}" ]]; then
        echo "fail:Expected git user.email '${expected_email}', got '$GIT_EMAIL'" >> "$TEST_OUTPUT"
    else
        echo "success:Git user.email correctly set: $GIT_EMAIL" >> "$TEST_OUTPUT"
    fi
}

test_repository () {
    # Verify we're in the right repository
    local expected_repo="${1}"
    current_repo=$(git config --get remote.origin.url | sed 's/.*github.com[:/]//' | sed 's/.git$//')
    if [[ "$current_repo" != "$expected_repo" ]]; then
        echo "fail:Wrong repository. Expected '$expected_repo', got '$current_repo'" >> "$TEST_OUTPUT"
        return
    fi
    echo "success:Correct repository: $current_repo" >> "$TEST_OUTPUT"
}

test_branch () {
    # Verify branch
    output_branch=${1}
    expected_branch=${2}
    if [[ -z "$output_branch" ]]; then
        echo "fail: branch-name output is empty" >> "$TEST_OUTPUT"
        return
    fi
    if [[ "$expected_branch" != "$output_branch" ]]; then
        echo "fail:Wrong branch. Expected '$expected_branch', got '$output_branch'" >> "$TEST_OUTPUT"
        return
    fi
    echo "success:branch-name output: $output_branch" >> "$TEST_OUTPUT"
}

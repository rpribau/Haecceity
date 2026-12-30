require_relative "../lib/ember"

describe Ember::Flame do
  it "burns" do
    expect(Ember.light(1).burn(2)).to eq(1)
  end

  it "is pending"

  it "costs #{1 + 1}" do
  end
end

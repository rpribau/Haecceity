require "json"
require "ember/flame"

module Ember
  def self.light(heat)
    Flame.new(heat)
  end
end

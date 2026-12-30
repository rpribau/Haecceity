require_relative "kindling"

module Ember
  class Flame < Source
    include Comparable
    attr_reader :heat

    def initialize(heat)
      @heat = heat
    end

    def burn(minutes)
      kindle(minutes)
      Kindling.new("oak").light
    end

    def hot?
      heat > 1
    end

    def avivar_ñ(minutes) = burn(minutes)

    class << self
      def make
        new(1)
      end
    end

    private

    def kindle(minutes)
      puts(minutes) if self.hot?
    end
  end
end

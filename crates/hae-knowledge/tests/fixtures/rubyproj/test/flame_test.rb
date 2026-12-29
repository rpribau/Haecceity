require "ember"

class FlameTest < Minitest::Test
  def test_burns
    assert_equal 1, Ember::Flame.new(1).burn(2)
  end

  test "it is hot" do
    helper()
  end

  def helper
  end
end

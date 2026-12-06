<?php
namespace League\OAuth2\Server\Entities { interface ScopeEntityInterface {} }
namespace League\OAuth2\Server\Entities\Traits {
  trait EntityTrait { protected $identifier; public function getIdentifier(){return $this->identifier;} public function setIdentifier($i){$this->identifier=$i;} }
  trait ScopeTrait {}
}
namespace OpenEMR\Common\Auth\OpenIDConnect\Repositories { class ScopeRepository {} }
namespace {
function xl($s) { return $s; }
$o = $argv[1];
$d = $o.'/src/Common/Auth/OpenIDConnect/';
foreach (['Entities/ScopePermissionObject.php', 'Entities/ScopeEntity.php', 'Entities/ResourceScopeEntityList.php', 'Entities/ServerScopeListEntity.php', 'Validators/ScopeValidatorFactory.php'] as $f) { require $d.$f; }
require $o.'/src/RestControllers/SMART/ScopeConsentResolver.php';
require $o.'/src/RestControllers/SMART/ScopePermissionParser.php';
use OpenEMR\RestControllers\SMART\{ScopeConsentResolver, ScopePermissionParser};
use OpenEMR\Common\Auth\OpenIDConnect\Repositories\ScopeRepository;
$cases = json_decode($argv[2], true);
$out = [];
foreach ($cases as $case) {
  $resolver = new ScopeConsentResolver();
  $filtered = $resolver->filterToClientRegistration($case['requested'], $case['registered']);
  $cards = (new ScopePermissionParser(new ScopeRepository()))->parseScopes($filtered);
  $granted = $resolver->resolve($filtered, $cards, $case['plain'], $case['grants']);
  $supported = array_map(fn($s) => ScopeConsentResolver::hasSupportedConstraint($s), $case['requested']);
  $out[] = ['case' => $case, 'filtered' => $filtered, 'cards' => (object) $cards, 'granted' => $granted, 'supported' => $supported];
}
echo json_encode($out, JSON_PRETTY_PRINT|JSON_UNESCAPED_SLASHES);
}
